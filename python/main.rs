mod identity;
mod bridge;
mod evidence;
mod wifi;
use evidence::{Installed, ReadKind};
use idevice::{
    installation_proxy::InstallationProxyClient,
    misagent::MisagentClient,
    provider::IdeviceProvider,
    usbmuxd::{Connection, UsbmuxdAddr},
    IdeviceService,
};
use isideload::{
    anisette::remote_v3::RemoteV3AnisetteProvider,
    auth::apple_account::{AppleAccount, TwoFactorCallbackParams, TwoFactorCallbackResponse},
    dev::developer_session::DeveloperSession,
    sideload::{
        builder::{ExtensionsBehavior, ExtensionsBehaviorSelection, MaxCertsBehavior},
        SideloaderBuilder,
    },
    util::{
        callbacks::{ExtensionsBehaviorCallbackBox, MaxCertsCallbackBox},
        keyring_storage::KeyringStorage,
    },
};
use isideload::{
    dev::{developer_session::TeamsApi, devices::DevicesApi},
    util::device::IdeviceInfo,
};
use plist::Value as P;
use rootcause::prelude::*;
use serde_json::{json, Value as J};
use sha2::{Digest, Sha256};
use std::{env, path::PathBuf};
use std::{
    io::{Read, Write},
    path::Path,
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;
const SERVICE: &str = "org.resignkit.desktop.v1";
fn step(s: &str) {
    println!("STAGE {s}");
    let _ = std::io::stdout().flush();
}
fn line() -> Result<Zeroizing<String>, Report> {
    let mut s = Zeroizing::new(String::new());
    std::io::stdin().read_line(&mut s)?;
    Ok(s)
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}
fn val<'a>(p: &'a P, k: &str) -> Result<&'a P, Report> {
    p.as_dictionary()
        .and_then(|d| d.get(k))
        .ok_or_else(|| report!("missing field"))
}
fn field<'a>(p: &'a P, k: &str) -> Result<&'a str, Report> {
    val(p, k)?
        .as_string()
        .ok_or_else(|| report!("invalid field"))
}
fn safe(name: &str) -> bool {
    !name.contains('\\')
        && !name.contains(':')
        && !name.chars().any(char::is_control)
        && name
            .trim_end_matches('/')
            .split('/')
            .all(|x| !matches!(x, "" | "." | ".."))
}
fn inspect() -> Result<J, Report> {
    let mut file = std::fs::File::open("Input.ipa")?;
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let mut z = zip::ZipArchive::new(file)?;
    let mut seen = std::collections::HashSet::new();
    let mut size = 0u64;
    let mut app = None;
    let mut ext = 0;
    let mut roots = std::collections::HashSet::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let n = f.name()?.into_owned();
        size = size.saturating_add(f.size());
        if size >= 8 << 30
            || !safe(&n)
            || f.is_symlink()
            || f.encrypted()
            || !seen.insert(n.trim_end_matches('/').to_lowercase())
        {
            bail!("unsafe archive")
        }
        if let Some(root) = n
            .strip_prefix("Payload/")
            .and_then(|s| s.split('/').next())
            .filter(|s| !s.is_empty())
        {
            roots.insert(root.to_string());
            if roots.len() != 1 || !root.ends_with(".app") {
                bail!("ambiguous payload")
            }
        }
        if n.ends_with(".appex/Info.plist") {
            ext += 1
        }
        if n.starts_with("Payload/") && n.ends_with(".app/Info.plist") {
            if app.is_some() || n.split('/').count() != 3 || f.size() > 4194304 {
                bail!("unsupported bundle")
            }
            let mut bytes = vec![];
            f.read_to_end(&mut bytes)?;
            let p: P = plist::from_bytes(&bytes)?;
            let bid = field(&p, "CFBundleIdentifier")?;
            if matches!(
                bid,
                "com.rileytestut.AltStore"
                    | "com.SideStore.SideStore"
                    | "app.stik.store"
                    | "com.kdt.livecontainer"
            ) {
                bail!("special app")
            }
            if bid.is_empty()
                || !bid
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
            {
                bail!("invalid bundle")
            }
            app = Some(
                json!({"source":bid,"name":field(&p,"CFBundleDisplayName").or_else(|_|field(&p,"CFBundleName")).unwrap_or(bid),"version":field(&p,"CFBundleShortVersionString").unwrap_or("?"),"build":field(&p,"CFBundleVersion")?}),
            );
        }
    }
    let mut j = app.ok_or_else(|| report!("no app"))?;
    j["extensions"] = json!(ext);
    j["sha"] = json!(hex::encode(hash.finalize()));
    Ok(j)
}
async fn read(device: &impl IdeviceProvider, bid: &str) -> Result<Option<Installed>, Report> {
    let mut attempts = 0;
    let mut apps = loop {
        let mut service = InstallationProxyClient::connect(device).await?;
        tokio::time::sleep(Duration::from_millis(800)).await;
        match service.get_apps(None, Some(vec![bid.into()])).await {
            Ok(apps) => break apps,
            Err(idevice::IdeviceError::Socket(e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof && attempts < 2 =>
            {
                attempts += 1;
                tokio::time::sleep(Duration::from_millis(700)).await;
            }
            Err(e) => return Err(e.into()),
        }
    };
    if let Some(a) = apps.remove(bid) {
        if field(&a, "CFBundleIdentifier")? != bid {
            bail!("different bundle")
        }
        return Ok(Some((
            field(&a, "Path")?.into(),
            val(&a, "Entitlements")?.clone(),
            field(&a, "CFBundleVersion")?.into(),
            field(&a, "CFBundleShortVersionString")
                .unwrap_or("?")
                .to_owned(),
            val(&a, "ProfileValidated").ok().and_then(P::as_boolean) == Some(true),
            evidence::digest(field(&a, "SignerIdentity").unwrap_or("").as_bytes()),
        )));
    }
    Ok(None)
}
fn tool(cmd: &str, args: &[&str], path: &Path) -> Result<Vec<u8>, Report> {
    let out = Command::new(cmd).args(args).arg(path).output()?;
    if !out.status.success() {
        bail!("verification failed")
    }
    Ok(out.stdout)
}
fn validate(
    path: &Path,
    bid: &str,
    team: &str,
    udid: &str,
    minimum: u64,
) -> Result<(P, String, u64, String), Report> {
    let p: P = plist::from_bytes(&tool(
        "/usr/bin/security",
        &["cms", "-D", "-i"],
        &path.join("embedded.mobileprovision"),
    )?)?;
    let ent: P = plist::from_bytes(&tool(
        "/usr/bin/codesign",
        &["-d", "--xml", "--entitlements", "-"],
        path,
    )?)?;
    let expiry = SystemTime::from(val(&p, "ExpirationDate")?.as_date().unwrap())
        .duration_since(UNIX_EPOCH)?
        .as_secs();
    let info = P::from_file(path.join("Info.plist"))?;
    let id = field(&info, "CFBundleIdentifier")?;
    let ident = format!("{team}.{id}");
    tool(
        "/usr/bin/codesign",
        &["-d", "--extract-certificates=leaf-"],
        path,
    )?;
    let leaf = std::fs::read("leaf-0")?;
    let fingerprint = hex::encode(Sha256::digest(&leaf));
    std::fs::remove_file("leaf-0")?;
    if !(if path.extension().unwrap() == "appex" {
        id.starts_with(&format!("{bid}."))
    } else {
        id == bid
    }) || field(&ent, "application-identifier")? != ident
        || field(&ent, "com.apple.developer.team-identifier")? != team
        || field(val(&p, "Entitlements")?, "application-identifier")? != ident
    {
        bail!("profile mismatch")
    }
    if !val(&p, "DeveloperCertificates")?
        .as_array()
        .unwrap()
        .contains(&P::Data(leaf))
    {
        bail!("certificate_missing")
    }
    if !val(&p, "ProvisionedDevices")?
        .as_array()
        .unwrap()
        .contains(&P::String(udid.into()))
    {
        bail!("device_not_covered")
    }
    if expiry <= minimum + 300 {
        bail!("expiry_short")
    }
    Ok((ent, field(&p, "UUID")?.into(), expiry, fingerprint))
}
async fn run() -> Result<J, Report> {
    let mode = env::args().nth(1).unwrap_or_default();
    if mode == "inspect" {
        step("archive");
        return inspect();
    }
    let addr = UsbmuxdAddr::default();
    if mode == "devices" {
        step("devices");
        let mut devices = vec![];
        for d in addr.connect(1).await?.get_devices().await? {
            if let Ok(Ok(info)) = tokio::time::timeout(
                Duration::from_secs(7),
                IdeviceInfo::from_device(&d.to_provider(addr.clone(), "ReSignKit")),
            )
            .await
            {
                if info.udid == d.udid {
                    devices.push(json!({"id":d.udid,"name":info.name,"link":if matches!(d.connection_type,Connection::Usb){"USB"}else{"Wi-Fi"}}))
                }
            }
        }
        let input = line()?;
        if !input.trim().is_empty() {
            let known: J = serde_json::from_str(&input)?;
            let mut candidates = None;
            if let Some(ids) = known["known"].as_array() {
                for id in ids.iter().filter_map(|x| x.as_str()).take(10) {
                    if devices.iter().any(|d| d["id"] == id) {
                        continue;
                    }
                    let saved = hints(&json!({"hints":known["addresses"][id]}));
                    for h in &saved {
                        if let Ok(Ok((_, name))) =
                            tokio::time::timeout(Duration::from_secs(10), wifi::verified(id, h))
                                .await
                        {
                            devices.push(json!({"id":id,"name":name,"host":h,"link":"Wi-Fi"}));
                            break;
                        }
                    }
                    if devices.iter().any(|d| d["id"] == id) {
                        continue;
                    }
                    if candidates.is_none() {
                        candidates = Some(wifi::hosts().await);
                    }
                    for host in candidates.as_ref().unwrap() {
                        if let Ok((_, name)) = wifi::verified(id, host).await {
                            devices.push(json!({"id":id,"name":name,"host":host,"link":"Wi-Fi"}));
                            break;
                        }
                    }
                }
            }
        }
        return Ok(json!(devices));
    }
    let cache = keyring::Entry::new(SERVICE, "session")?;
    if mode == "clear" {
        match cache.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => (),
            Err(e) => return Err(e.into()),
        }
        return Ok(json!({}));
    }
    let req: J = if mode == "probe" {
        json!({"email":"probe@example.invalid"})
    } else {
        serde_json::from_str(&line()?)?
    };
    if mode == "check" || mode == "recover" {
        return evidence::check(&req, mode == "recover").await;
    }
    let replace = mode == "renew" && req["replaceLegacy"] == true && req["legacyReview"] == true;
    if req.get("verification").is_some() || (req["legacyReview"] == true && !replace) {
        step("needs_review");
        bail!("readback required")
    }
    step("session");
    type Ticket = (
        isideload::auth::apple_account::AppToken,
        String,
        String,
        String,
    );
    let saved: Option<Ticket> = if matches!(mode.as_str(), "login" | "probe") {
        None
    } else {
        Some(serde_json::from_str(&Zeroizing::new(
            cache.get_password()?,
        ))?)
    };
    let email = saved
        .as_ref()
        .map(|t| t.2.clone())
        .unwrap_or_else(|| req["email"].as_str().unwrap_or("").trim().to_lowercase());
    if email.is_empty() {
        bail!("account")
    }
    // Retry only the public service lookup, before reading a password.
    let mut attempts = 0;
    let mut account = loop {
        step("anisette");
        let provider = RemoteV3AnisetteProvider::default_provider()?
            .set_serial_number("0".into())
            .set_storage(Box::new(KeyringStorage::new(SERVICE.into())))
            .set_url("https://mac-ani.jkcoxson.com");
        step("apple_lookup");
        match AppleAccount::builder(&email)
            .anisette_provider(provider)
            .err_429_retries(Some(0))
            .build()
            .await
        {
            Ok(account) => break account,
            Err(e) if attempts < 1 && format!("{e:?}").contains("Failed to fetch URL Bag") => {
                attempts += 1;
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            Err(e) => return Err(e.into()),
        }
    };
    if mode == "probe" {
        return Ok(json!({"lookup":true}));
    }
    step("session");
    let mut session = if let Some((token, id, _, team)) = saved {
        let expiry = if token.expiry > 100000000000 {
            token.expiry / 1000
        } else {
            token.expiry
        };
        if expiry < now() + 120 || req["team"] != team {
            bail!("expired")
        }
        DeveloperSession::new(
            token,
            id,
            account.grandslam_client.clone(),
            account.anisette_generator.clone(),
        )
    } else {
        step("login");
        let pw = line()?;
        account
            .login(
                pw.trim_end_matches(['\r', '\n']),
                |params: TwoFactorCallbackParams| async move {
                    if params.unknown || params.last_error.is_some() {
                        return Ok(TwoFactorCallbackResponse::Abort);
                    }
                    step("code");
                    let code = line()?;
                    let c = code.trim();
                    if c.len() != 6 || !c.bytes().all(|x| x.is_ascii_digit()) {
                        return Ok(TwoFactorCallbackResponse::Abort);
                    }
                    Ok(TwoFactorCallbackResponse::SubmitCode(c.into()))
                },
            )
            .await?;
        DeveloperSession::from_account(&mut account).await?
    };
    step("session");
    let teams = session.list_teams().await?;
    let team = teams
        .into_iter()
        .find(|t| mode == "login" || req["team"] == t.team_id)
        .ok_or_else(|| report!("team"))?;
    let tid = team.team_id.clone();
    if matches!(mode.as_str(),"exportP12"|"importP12") {
        use isideload::dev::certificates::CertificatesApi;
        step("certificates");
        if req["team"]!=tid {bail!("wrong team")}
        let export=mode=="exportP12";
        let allowed=session.list_ios_certs(&team).await?.into_iter()
            .filter(|c|c.machine_name.as_deref()==Some("ReSignKit") && c.machine_id.is_some())
            .filter_map(|c|c.cert_content)
            .filter(|der|!export || req["fingerprint"]==hex::encode(Sha256::digest(der.as_ref())))
            .map(|der|hex::encode(der.as_ref())).collect();
        let pw=line()?;
        return identity::transfer(export,&req,&email,allowed,pw.trim_end_matches(['\r','\n']));
    }
    if mode == "certificates" || mode == "revoke" {
        use isideload::dev::certificates::CertificatesApi;
        step("certificates");
        let mut certs = session.list_all_development_certs(&team,None).await?;
        if mode == "revoke" {
            let fp=req["confirmedFingerprint"].as_str().unwrap_or_default();
            let matches=|c: &isideload::dev::certificates::DevelopmentCertificate| c.cert_content.as_ref().is_some_and(|b| hex::encode(Sha256::digest(b.as_ref()))==fp);
            if fp.len()!=64 || req["team"]!=tid || certs.iter().filter(|c|matches(c)).count()!=1 {bail!("certificate changed")}
            let serial=certs.iter().find(|c| matches(c)).and_then(|c|c.serial_number.clone()).filter(|s| !s.is_empty()).ok_or_else(||report!("missing serial"))?;
            if certs.iter().filter(|c|c.serial_number.as_ref()==Some(&serial)).count()!=1 {bail!("ambiguous")}
            step("revoke");
            session.revoke_development_cert(&team,&serial,None).await?;
            certs=session.list_all_development_certs(&team,None).await?;
            if certs.iter().any(|c| matches(c) || c.serial_number.as_ref()==Some(&serial)) {bail!("unconfirmed")}
        }
        let mut rows = vec![];
        for cert in certs {
            let origin = match cert
                .machine_name
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "iloader" => "iLoader",
                "resignkit" => "ReSignKit",
                "altstore" | "altserver" => "AltStore",
                "sidestore" => "SideStore",
                "autosigner" => "AutoSigner",
                _ => "Other",
            };
            let fingerprint = cert
                .cert_content
                .as_ref()
                .map(|bytes| hex::encode(Sha256::digest(bytes.as_ref())));
            let expires = cert.expiration_date.map(|date| {
                SystemTime::from(date)
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
            });
            rows.push(json!({"kind":cert.certificate_type.as_ref().and_then(|t|t.name.as_deref()).or(cert.certificate_platform.as_deref()).unwrap_or("开发证书"),"canRevoke":cert.serial_number.as_ref().is_some_and(|s| !s.is_empty()),"origin":origin,"fingerprint":fingerprint,"expires":expires}));
        }
        use isideload::dev::app_ids::AppIdsApi;
        let quota = session.list_app_ids(&team, None).await.ok();
        return Ok(
            json!({"certs":rows,"appIDs":quota.as_ref().map(|q|q.app_ids.iter().map(|a|{
                let expires=a.expiration_date.as_ref().and_then(|date|SystemTime::from(date.clone()).duration_since(UNIX_EPOCH).ok()).map(|d|d.as_secs());
                json!({"name":a.name,"identifier":a.identifier,"expires":expires})
            }).collect::<Vec<_>>()),"available":quota.as_ref().and_then(|q| q.available_quantity),"max":quota.and_then(|q|q.max_quantity)}),
        );
    }
    if mode == "login" {
        cache.set_password(&Zeroizing::new(serde_json::to_string(&(
            &session.token,
            &session.adsid,
            email,
            &tid,
        ))?))?;
        return Ok(json!({"team":tid}));
    }
    if !matches!(mode.as_str(), "install" | "renew" | "check" | "preflight") {
        bail!("mode")
    }
    let source = req["source"].as_str().unwrap_or("");
    let udid = req["device"].as_str().unwrap_or("");
    let bid = format!("{source}.{tid}");
    let (before,profiles,host,device_name)=bridge::read(&req,&bid).await?;
    if let ReadKind::Preflight(Some(id))=evidence::preflight(&req) {
        if evidence::find_profile(&profiles,id).is_none(){step("profile_absent");bail!("profile")}
    }
    step("before");
    if mode == "preflight" {
        use isideload::dev::certificates::CertificatesApi;
        step("certificates");
        let certs = session.list_ios_certs(&team).await?;
        return Ok(
            json!({"installed":before.is_some(),"certificates":certs.len(),"reusable_candidates":certs.iter().filter(|c| c.machine_name.as_deref()==Some("ReSignKit")).count()}),
        );
    }
    if before.is_some() && req["onlyNew"] == true && mode == "install" {
        bail!("already exists")
    }
    let old = req["expires"].as_u64().unwrap_or(0);
    let mut baseline = req.clone();
    if replace {
        let app = before.as_ref().ok_or_else(|| report!("missing app"))?;
        evidence::match_app(&req, app).map_err(|reason| {
            step(reason);
            report!("changed app")
        })?;
        baseline["path"] = json!(app.0);
    }
    let req = baseline;
    if let Some((path, ent, build, version, ..)) = &before {
        if old != 0 && req["path"] != *path {
            step("legacy_path");
            bail!("different path")
        }

        if field(ent, "application-identifier")? != format!("{tid}.{bid}")
            || (old != 0
                && (req["path"] != *path
                    || req["ent"] != serde_json::to_value(ent)?
                    || (mode == "renew" && (req["build"] != *build || req["version"] != *version))))
        {
            bail!("changed")
        }
    } else if mode != "install" || old != 0 {
        bail!("missing")
    }
    if old == 0 && mode != "install" {
        bail!("missing state")
    }
    step("archive");
    let mut result = inspect()?;
    if result["sha"] != req["sha"] || result["source"] != source {
        bail!("changed")
    }
    step("register");
    if mode == "install" {
        session
            .ensure_device_registered(&team, &device_name, udid, None)
            .await?;
    } else if !session
        .list_devices(&team, None)
        .await?
        .iter()
        .any(|x| x.device_number == udid)
    {
        bail!("not registered")
    }
    let mut signer = SideloaderBuilder::<MaxCertsCallbackBox, ExtensionsBehaviorCallbackBox>::new(
        session, email,
    )
    .machine_name("ReSignKit".into())
    .storage(Box::new(KeyringStorage::new(SERVICE.into())))
    .extensions_behavior(ExtensionsBehaviorSelection::Fixed(
        ExtensionsBehavior::RegisterAll,
    ))
    .max_certs_behavior(MaxCertsBehavior::Error)
    .build();
    let previous = before.as_ref().map(|b| &b.1);
    let memory = memory_options(&req, previous);
    step("sign");
    let (app, _) = signer
        .sign_app(
            PathBuf::from("Input.ipa").canonicalize()?,
            Some(team),
            Some(|_: f32| async {}),
            None,
            None,
            memory,
            preserve_absent_group(&mode, previous),
        )
        .await?;
    step("verify");
    tool(
        "/usr/bin/codesign",
        &["--verify", "--deep", "--strict"],
        &app,
    )?;
    let min = if mode == "renew" {
        now().max(old)
    } else {
        now()
    };
    let (ent, uuid, mut expiry, fingerprint) = validate(&app, &bid, &tid, udid, min)?;
    let mut proofs = json!({});
    proofs[field(&ent, "application-identifier")?] = evidence::proof(&app, &uuid, expiry)?;
    let mut extensions = json!({});
    let mut count = 0;
    if app.join("PlugIns").exists() {
        for item in std::fs::read_dir(app.join("PlugIns"))? {
            let path = item?.path();
            if path.extension().is_some_and(|e| e == "appex") {
                count += 1;
                let (rights, ext_uuid, date, cert) = validate(&path, &bid, &tid, udid, min)?;
                if cert != fingerprint {
                    bail!("extension_changed")
                }
                proofs[field(&rights, "application-identifier")?] =
                    evidence::proof(&path, &ext_uuid, date)?;
                extensions[field(&rights, "application-identifier")?] =
                    serde_json::to_value(&rights)?;
                expiry = expiry.min(date);
            }
        }
    }
    if mode == "renew" && req["fingerprint"] != fingerprint {
        bail!("certificate_changed")
    }
    if result["extensions"] != count || (mode == "renew" && req["extensionRights"] != extensions) {
        bail!("extension_changed")
    }
    result["fingerprint"] = json!(fingerprint);
    result["extensionRights"] = extensions;
    result["signedAt"] = json!(now());
    verify_memory(previous, &ent, memory)?;
    result["ent"] = serde_json::to_value(&ent)?;
    result["profile"] = json!(uuid);
    result["expires"] = json!(expiry);
    result["proofs"] = proofs;
    result["oldPath"] = json!(before.as_ref().map(|a| &a.0));
    result["team"] = json!(tid);
    result["device"] = json!(udid);
    result["transaction"] = req["transaction"].clone();

    let mut refresh=req.clone();
    if !host.is_empty(){refresh["host"]=json!(host);}
    step("pack");
    prepare_archive(&app)?;
    bridge::call(&refresh,&bid,Some((&result,&before))).await?;
    evidence::confirm(&refresh,&result,&[3,6,12]).await
}
async fn verify_profile(d: &impl IdeviceProvider, id: &str) -> Result<bool, Report> {
    let mut mis = MisagentClient::connect(d).await?;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let profiles = mis.copy_all().await?;
    Ok(evidence::find_profile(&profiles, id).is_some())
}
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    std::panic::set_hook(Box::new(|_| step("internal")));
    let _ = rustls::crypto::ring::default_provider().install_default();
    let _ = isideload::init();
    match tokio::time::timeout(Duration::from_secs(900), run()).await {
        Ok(Ok(result)) => {
            println!("RESULT {result}");
            return;
        }
        Ok(Err(e)) => {
            if format!("{e:?}").contains("Failed to provision") {
                step("anisette");
            }
            for c in [
                "-20970",
                "-22410",
                "7460",
                "expiry_short",
                "certificate_changed",
                "extension_changed",
                "memory_limit",
                "virtual_address",
                "permissions_changed",
                "installation_changed",
                "device_not_covered",
                "certificate_missing",
                "profile mismatch",
                "identity required",
                "special app",
            ] {
                if format!("{e:?}").contains(c) {
                    step(c);
                    break;
                }
            }
        }
        Err(_) => step("timeout"),
    }
    std::process::exit(1)
}

const MEMORY: [&str; 2] = [
    "com.apple.developer.kernel.increased-memory-limit",
    "com.apple.developer.kernel.extended-virtual-addressing",
];
fn memory_options(req: &J, previous: Option<&P>) -> [Option<bool>; 2] {
    std::array::from_fn(|i| {
        req[["memoryLimit", "virtualAddress"][i]]
            .as_bool()
            .or_else(|| {
                previous.map(|p| {
                    p.as_dictionary()
                        .and_then(|d| d.get(MEMORY[i]))
                        .and_then(P::as_boolean)
                        .unwrap_or(false)
                })
            })
    })
}
fn verify_memory(
    previous: Option<&P>,
    signed: &P,
    options: [Option<bool>; 2],
) -> Result<(), Report> {
    let mut expected = previous.cloned();
    for (i, key) in MEMORY.iter().enumerate() {
        if let Some(enabled) = options[i] {
            let value = signed.as_dictionary().and_then(|d| d.get(*key));
            if value.and_then(P::as_boolean).unwrap_or(false) != enabled {
                if i == 0 {
                    bail!("memory_limit")
                }
                bail!("virtual_address")
            }
            if let Some(d) = expected.as_mut().and_then(P::as_dictionary_mut) {
                d.remove(*key);
                if let Some(v) = value {
                    d.insert((*key).into(), v.clone());
                }
            }
        }
    }
    if expected.as_ref().is_some_and(|p| p != signed) {
        bail!("permissions_changed")
    }
    Ok(())
}

#[test]
fn memory_preserves_previous_and_checks_both_rights() {
    let mut d = plist::Dictionary::new();
    d.insert(MEMORY[0].into(), true.into());
    let old = P::Dictionary(d.clone());
    assert_eq!(
        memory_options(&json!({}), Some(&old)),
        [Some(true), Some(false)]
    );
    let opts = memory_options(
        &json!({"memoryLimit":false,"virtualAddress":true}),
        Some(&old),
    );
    assert!(verify_memory(Some(&old), &old, opts).is_err());
    d.remove(MEMORY[0]);
    assert!(verify_memory(None, &P::Dictionary(d.clone()), opts).is_err());
    d.insert(MEMORY[1].into(), true.into());
    verify_memory(Some(&old), &P::Dictionary(d.clone()), opts).unwrap();
    d.insert("other".into(), true.into());
    assert!(verify_memory(Some(&old), &P::Dictionary(d), opts).is_err());
}

// Use a unique IPA so a failed transfer cannot leave stale bundle files
// in the next upgrade. Only the final Upgrade request can modify the app.
fn prepare_archive(app: &Path) -> Result<PathBuf, Report> {
    let payload = app.parent().ok_or_else(|| report!("no payload"))?;
    if payload.file_name().and_then(|s| s.to_str()) != Some("Payload") {
        bail!("bad payload")
    }
    let local = env::current_dir()?.join("Upgrade.ipa");
    let zip = Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--norsrc", "--keepParent"])
        .arg(payload)
        .arg(&local)
        .output()?;
    if !zip.status.success() {
        bail!("archive failed")
    }
    Ok(local)
}

async fn open_channel(
    d: &impl IdeviceProvider,
) -> Result<(idevice::afc::AfcClient, Option<u64>), idevice::IdeviceError> {
    let mut afc = idevice::afc::AfcClient::connect(d).await?;
    step("afc_ready");
    let free = afc
        .get_device_info_raw()
        .await?
        .get("FSFreeBytes")
        .and_then(|s| s.parse::<u64>().ok());
    Ok((afc, free))
}

fn channel_stage(e: &idevice::IdeviceError) -> &'static str {
    use idevice::{afc::errors::AfcError as A, IdeviceError as E};
    match e {
        E::Afc(A::NoSpaceLeft) => "afc_space",
        E::Afc(A::PermDenied) => "afc_denied",
        E::Socket(err) => match err.kind() {
            std::io::ErrorKind::UnexpectedEof => "afc_eof",
            std::io::ErrorKind::ConnectionReset => "afc_reset",
            std::io::ErrorKind::BrokenPipe => "afc_pipe",
            std::io::ErrorKind::TimedOut => "afc_timeout",
            std::io::ErrorKind::ConnectionAborted => "afc_abort",
            _ => "afc_socket",
        },
        _ => "afc_service",
    }
}

async fn upgrade_archive(
    d: &impl IdeviceProvider,
    local: &Path,
    bid: &str,
    expected: &Installed,
    mut afc: idevice::afc::AfcClient,
    candidate: &J,
    uploading: &mut bool,
) -> Result<bool, Report> {
    use idevice::afc::opcode::AfcFopenMode;
    step("local_read");
    let mut input = std::fs::File::open(local)?;
    let size = input.metadata()?.len();
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let remote = format!("PublicStaging/resignkit-{}-{nonce}.ipa", std::process::id());
    *uploading = true;
    step("afc_open");
    let result: Result<bool, Report> = async {
        let mut file = match tokio::time::timeout(
            Duration::from_secs(20),
            afc.open(remote.clone(), AfcFopenMode::WrOnly),
        )
        .await
        {
            Ok(Ok(file)) => file,
            Ok(Err(e)) => {
                step(channel_stage(&e));
                return Err(e.into());
            }
            Err(_) => {
                step("afc_timeout");
                bail!("open stalled")
            }
        };
        step("transfer");
        let mut sent = 0u64;
        let mut next = 10;
        let mut buf = vec![0u8; 128 * 1024];
        let upload: Result<(), Report> = async {
            loop {
                let n = input.read(&mut buf).inspect_err(|_| step("local_read"))?;
                if n == 0 {
                    break;
                }
                match tokio::time::timeout(Duration::from_secs(45), file.write_entire(&buf[..n]))
                    .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        step(channel_stage(&e));
                        return Err(e.into());
                    }
                    Err(_) => {
                        step("afc_timeout");
                        bail!("upload stalled")
                    }
                }
                sent += n as u64;
                while sent * 100 >= next * size && next < 100 {
                    step(&format!("upload_{next}"));
                    next += 10;
                }
            }
            Ok(())
        }
        .await;
        if let Err(error) = upload {
            // Preserve the original error even when the transport is already dead.
            let _ = tokio::time::timeout(Duration::from_secs(2), file.close()).await;
            return Err(error);
        }
        step("afc_close");
        tokio::time::timeout(Duration::from_secs(10), file.close())
            .await
            .map_err(|_| {
                step("afc_timeout");
                report!("close timeout")
            })?
            .inspect_err(|e| step(channel_stage(e)))?;
        step("afc_size");
        let meta = afc.get_file_info_raw(remote.clone()).await?;
        if size == 0 || meta.get("st_size").and_then(|v| v.parse::<u64>().ok()) != Some(size) {
            bail!("upload incomplete")
        }
        *uploading = false;
        step("precheck");
        if read(d, bid).await?.as_ref() != Some(expected) {
            bail!("installation_changed")
        }
        step("proxy_connect");
        let mut svc = InstallationProxyClient::connect(d).await?;
        evidence::checkpoint(candidate)?;
        step("write");
        let receipt = tokio::time::timeout(
            Duration::from_secs(180),
            svc.upgrade_with_callback(remote.clone(), None, async |_| {}, ()),
        )
        .await;
        Ok(match receipt {
            Ok(Ok(())) => true,
            Ok(Err(idevice::IdeviceError::InstallationProxy(_))) => {
                step("receipt_error");
                false
            }
            Ok(Err(_)) => {
                step("receipt_missing");
                false
            }
            Err(_) => {
                step("receipt_timeout");
                false
            }
        })
    }
    .await;
    if !matches!(result, Ok(false)) {
        let _ = tokio::time::timeout(Duration::from_secs(5), afc.remove(remote)).await;
    }
    result
}

struct Link {
    d: wifi::Route,
    info: IdeviceInfo,
    before: Option<Installed>,
    profiles: Vec<Vec<u8>>,
    beat: Option<wifi::Heartbeat>,
}
async fn probe_link(
    d: wifi::Route,
    udid: &str,
    bid: &str,
    kind: ReadKind<'_>,
    progress: bool,
    stage: &mut &'static str,
) -> Result<Link, Report> {
    *stage = "pairing";
    let info =
        tokio::time::timeout(Duration::from_secs(10), IdeviceInfo::from_device(&d)).await??;
    if info.udid != udid {
        *stage = "wrong_device";
        bail!("identity")
    }
    let beat = if d.label() == "ReSignKit-WiFi" {
        *stage = "heartbeat";
        if progress {
            step(*stage)
        }
        Some(tokio::time::timeout(Duration::from_secs(9), wifi::heartbeat(&d)).await??)
    } else {
        None
    };
    let mut profiles = vec![];
    let before = if matches!(kind, ReadKind::Profiles) {
        *stage = "read_profile";
        if progress {
            step(*stage)
        }
        profiles = tokio::time::timeout(Duration::from_secs(22), async {
            let mut mis = MisagentClient::connect(&d).await?;
            tokio::time::sleep(Duration::from_millis(800)).await;
            mis.copy_all().await
        })
        .await??;
        None
    } else {
        *stage = "read_device";
        if progress {
            step(*stage)
        }
        let installed = tokio::time::timeout(Duration::from_secs(20), read(&d, bid)).await??;
        if let ReadKind::Preflight(Some(id)) = kind {
            *stage = "read_profile";
            if progress {
                step(*stage)
            }
            if !tokio::time::timeout(Duration::from_secs(20), verify_profile(&d, id)).await?? {
                *stage = "profile_absent";
                bail!("profile absent")
            }
        }
        installed
    };
    Ok(Link {
        profiles,
        d,
        info,
        before,
        beat,
    })
}
fn hints(req: &J) -> Vec<String> {
    let mut v = vec![];
    for h in req["host"].as_str().into_iter().chain(
        req["hints"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(J::as_str),
    ) {
        if wifi::local(h) && !v.iter().any(|a| a == h) && v.len() < 4 {
            v.push(h.to_string())
        }
    }
    v
}
async fn connect_read(
    req: &J,
    bid: &str,
    kind: ReadKind<'_>,
    progress: bool,
) -> Result<Link, Report> {
    let udid = req["device"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| report!("missing device"))?;
    let mut stage = "discovery";
    let mut best = "discovery";
    let routes = [
        "discovery",
        "pairing",
        "wrong_device",
        "heartbeat",
        "read_device",
        "read_profile",
        "profile_absent",
    ];
    let search = async {
        for pass in 0..if progress { 2 } else { 1 } {
            if pass > 0 {
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            if progress {
                step("discovery")
            }
            let addr = UsbmuxdAddr::default();
            let mut queue = vec![];
            if let Ok(Ok(list)) = tokio::time::timeout(Duration::from_secs(4), async {
                addr.connect(1).await?.get_devices().await
            })
            .await
            {
                for found in list.into_iter().filter(|x| x.udid == udid) {
                    let usb = matches!(found.connection_type, Connection::Usb);
                    let route = wifi::Route::Mux(found.to_provider(
                        addr.clone(),
                        if usb { "ReSignKit" } else { "ReSignKit-WiFi" },
                    ));
                    if usb {
                        queue.insert(0, route)
                    } else {
                        queue.push(route)
                    }
                }
            }
            let saved = hints(req);
            for phase in 0..3 {
                let hosts = match phase {
                    0 => vec![],
                    1 => saved.clone(),
                    _ => wifi::hosts()
                        .await
                        .into_iter()
                        .filter(|h| !saved.contains(h))
                        .collect(),
                };
                for h in hosts {
                    if let Ok(Ok(w)) =
                        tokio::time::timeout(Duration::from_secs(5), wifi::Wifi::paired(udid, &h))
                            .await
                    {
                        queue.push(wifi::Route::Direct(w))
                    }
                }
                for d in queue.drain(..) {
                    if progress {
                        step("pairing")
                    }
                    if let Ok(link) = probe_link(d, udid, bid, kind, progress, &mut stage).await {
                        return Some(link);
                    }
                    if progress {
                        step(stage)
                    }
                    if routes.iter().position(|s| s == &stage)
                        > routes.iter().position(|s| s == &best)
                    {
                        best = stage
                    }
                    if stage == "profile_absent" && !progress {
                        return None;
                    }
                }
            }
        }
        None
    };
    if let Ok(Some(link)) =
        tokio::time::timeout(Duration::from_secs(if progress { 100 } else { 52 }), search).await
    {
        return Ok(link);
    }
    step(if best == "discovery" { stage } else { best });
    bail!("read failed")
}

#[test]
fn only_local_deduplicated_hints() {
    let h = hints(
        &json!({"host":"tablet.local.","hints":["tablet.local.","10.1.1.2","8.8.8.8","localhost","host.invalid","127.0.0.1","::1"]}),
    );
    assert_eq!(h, vec!["tablet.local.", "10.1.1.2"]);
}

fn preserve_absent_group(mode: &str, previous: Option<&P>) -> bool {
    matches!(mode, "install" | "renew")
        && previous
            .and_then(P::as_dictionary)
            .is_some_and(|d| !d.contains_key("com.apple.security.application-groups"))
}

#[cfg(test)]
mod group_tests {
    use super::*;
    use isideload::sideload::sideloader::preserve_main_group_absence;
    const GROUPS: &str = "com.apple.security.application-groups";
    const MAIN: &str = "org.example.demo.TEST";
    const AUTO: &str = "group.org.example.demo.TEST";

    fn rights(groups: Option<&[&str]>) -> plist::Dictionary {
        let mut d = plist::Dictionary::new();
        d.insert(
            "keychain-access-groups".into(),
            P::Array(vec!["TEST.org.example.demo".into()]),
        );
        d.insert(MEMORY[0].into(), true.into());
        if let Some(values) = groups {
            d.insert(
                GROUPS.into(),
                P::Array(values.iter().map(|g| P::from(*g)).collect()),
            );
        }
        d
    }

    #[test]
    fn upgrade_and_renew_keep_absence_and_all_other_rights() {
        let old = P::Dictionary(rights(None));
        for mode in ["install", "renew"] {
            let mut signed = rights(Some(&[AUTO]));
            let options = memory_options(&json!({}), Some(&old));
            assert!(verify_memory(Some(&old), &P::Dictionary(signed.clone()), options).is_err());
            preserve_main_group_absence(
                &mut signed,
                preserve_absent_group(mode, Some(&old)),
                MAIN,
                MAIN,
            );
            assert_eq!(signed, rights(None));
            verify_memory(Some(&old), &P::Dictionary(signed.clone()), options).unwrap();
            signed.remove("keychain-access-groups");
            assert!(verify_memory(Some(&old), &P::Dictionary(signed), options).is_err());
        }
    }

    #[test]
    fn fresh_install_unreadable_or_existing_group_is_unchanged() {
        let invalid = P::String("invalid".into());
        let existing = P::Dictionary(rights(Some(&[AUTO])));
        let empty = P::Dictionary(rights(Some(&[])));
        for previous in [None, Some(&invalid), Some(&existing), Some(&empty)] {
            let mut signed = rights(Some(&[AUTO]));
            preserve_main_group_absence(
                &mut signed,
                preserve_absent_group("install", previous),
                MAIN,
                MAIN,
            );
            assert_eq!(signed, rights(Some(&[AUTO])));
        }
    }

    #[test]
    fn custom_multiple_empty_and_malformed_groups_still_fail_comparison() {
        let old = P::Dictionary(rights(None));
        for groups in [
            P::Array(vec!["group.custom".into()]),
            P::Array(vec![AUTO.into(), "group.custom".into()]),
            P::Array(vec![]),
            P::Array(vec![true.into()]),
            AUTO.into(),
        ] {
            let mut signed = rights(None);
            signed.insert(GROUPS.into(), groups);
            let original = signed.clone();
            preserve_main_group_absence(&mut signed, true, MAIN, MAIN);
            assert_eq!(signed, original);
            assert!(verify_memory(Some(&old), &P::Dictionary(signed), [None; 2]).is_err());
        }
    }

    #[test]
    fn extension_is_not_modified() {
        let mut ext = rights(Some(&[AUTO]));
        preserve_main_group_absence(&mut ext, true, "org.example.demo.widget.TEST", MAIN);
        assert_eq!(ext, rights(Some(&[AUTO])));
    }

    #[test]
    fn explicit_memory_selection_is_still_required() {
        let old = P::Dictionary(rights(None));
        let mut signed = rights(Some(&[AUTO]));
        preserve_main_group_absence(&mut signed, true, MAIN, MAIN);
        let options = memory_options(
            &json!({"memoryLimit":false,"virtualAddress":true}),
            Some(&old),
        );
        assert!(verify_memory(Some(&old), &P::Dictionary(signed.clone()), options).is_err());
        signed.remove(MEMORY[0]);
        signed.insert(MEMORY[1].into(), true.into());
        verify_memory(Some(&old), &P::Dictionary(signed), options).unwrap();
    }
}

#[test]
fn channel_errors_are_classified_without_raw_messages() {
    use idevice::{afc::errors::AfcError as A, IdeviceError as E};
    assert_eq!(
        channel_stage(&E::Socket(std::io::ErrorKind::UnexpectedEof.into())),
        "afc_eof"
    );
    assert_eq!(
        channel_stage(&E::Socket(std::io::ErrorKind::ConnectionReset.into())),
        "afc_reset"
    );
    assert_eq!(channel_stage(&E::Afc(A::NoSpaceLeft)), "afc_space");
    assert_eq!(channel_stage(&E::Afc(A::PermDenied)), "afc_denied");
    assert_eq!(
        channel_stage(&E::Socket(std::io::Error::other("private"))),
        "afc_socket"
    );
}

#[tokio::test]
async fn disconnected_upload_close_returns_error_without_panicking() {
    use tokio::io::AsyncWriteExt;
    let (socket, mut peer) = tokio::io::duplex(1024);
    for n in [idevice::afc::MAGIC, 48, 48, 0, 14, 1] {
        peer.write_u64_le(n).await.unwrap();
    }
    let mut client = idevice::afc::AfcClient::new(idevice::Idevice::new(Box::new(socket), "test"));
    let mut file = client
        .open("test.ipa", idevice::afc::opcode::AfcFopenMode::WrOnly)
        .await
        .unwrap();
    drop(peer);
    assert!(file.write_entire(b"payload").await.is_err());
    assert!(file.close().await.is_err());
}
