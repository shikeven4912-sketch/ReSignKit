mod wifi;
use idevice::{
    IdeviceService,
    installation_proxy::InstallationProxyClient,
    misagent::MisagentClient,
    provider::IdeviceProvider,
    usbmuxd::{Connection, UsbmuxdAddr},
};
use isideload::{
    anisette::remote_v3::RemoteV3AnisetteProvider,
    auth::apple_account::{AppleAccount, TwoFactorCallbackParams, TwoFactorCallbackResponse},
    dev::developer_session::DeveloperSession,
    sideload::{
        SideloaderBuilder,
        builder::{ExtensionsBehavior, ExtensionsBehaviorSelection, MaxCertsBehavior},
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
use serde_json::{Value as J, json};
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
async fn read(
    device: &impl IdeviceProvider,
    bid: &str,
) -> Result<Option<(String, P, String)>, Report> {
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
        return Ok(Some((
            field(&a, "Path")?.into(),
            val(&a, "Entitlements")?.clone(),
            field(&a, "CFBundleVersion")?.into(),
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
        || !val(&p, "DeveloperCertificates")?
            .as_array()
            .unwrap()
            .contains(&P::Data(leaf))
        || !val(&p, "ProvisionedDevices")?
            .as_array()
            .unwrap()
            .contains(&P::String(udid.into()))
        || expiry <= minimum + 300
    {
        bail!("profile mismatch")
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
    if mode == "certificates" {
        use isideload::dev::certificates::CertificatesApi;
        step("certificates");
        let certs = session.list_ios_certs(&team).await?;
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
            rows.push(json!({"origin":origin,"fingerprint":fingerprint,"expires":expires}));
        }
        use isideload::dev::app_ids::AppIdsApi;
        let quota = session.list_app_ids(&team, None).await.ok();
        return Ok(
            json!({"certs":rows,"available":quota.as_ref().and_then(|q| q.available_quantity),"max":quota.and_then(|q|q.max_quantity)}),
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
    let udid = req["device"].as_str().unwrap_or("");
    step("device");
    let mut mux = addr.connect(1).await?;
    if let Ok(found) = mux.get_device(udid).await {
        return deploy(
            found.to_provider(
                addr,
                if matches!(found.connection_type, Connection::Usb) {
                    "ReSignKit"
                } else {
                    "ReSignKit-WiFi"
                },
            ),
            req,
            mode,
            email,
            session,
            team,
        )
        .await;
    }
    let hint = req["host"].as_str().unwrap_or("");
    if !hint.is_empty() {
        if let Ok((tcp, _)) = wifi::verified(udid, hint).await {
            return deploy(tcp, req, mode, email, session, team).await;
        }
    }
    for host in wifi::hosts().await {
        if host != hint
            && let Ok((tcp, _)) = wifi::verified(udid, &host).await
        {
            return deploy(tcp, req, mode, email, session, team).await;
        }
    }
    bail!("offline")
}
async fn deploy(
    d: impl IdeviceProvider,
    req: J,
    mode: String,
    email: String,
    mut session: DeveloperSession,
    team: isideload::dev::teams::DeveloperTeam,
) -> Result<J, Report> {
    let tid = team.team_id.clone();
    let udid = req["device"].as_str().unwrap_or("");
    let source = req["source"].as_str().unwrap_or("");
    let bid = format!("{source}.{tid}");
    let info = IdeviceInfo::from_device(&d).await?;
    if info.udid != udid {
        bail!("device")
    }
    let _heartbeat = if d.label() == "ReSignKit-WiFi" {
        Some(wifi::heartbeat(&d).await?)
    } else {
        None
    };
    step("read_device");
    let before = read(&d, &bid).await?;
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
    if let Some((path, ent, _)) = &before {
        if field(ent, "application-identifier")? != format!("{tid}.{bid}")
            || (old != 0 && (req["path"] != *path || req["ent"] != serde_json::to_value(ent)?))
        {
            bail!("changed")
        }
    } else if mode != "install" || old != 0 {
        bail!("missing")
    }
    if old != 0 {
        step("read_profile");
        verify_profile(&d, req["profile"].as_str().unwrap_or("")).await?;
        if mode == "check" {
            return Ok(json!({}));
        }
    } else if mode != "install" {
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
            .ensure_device_registered(&team, &info.name, udid, None)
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
    step("sign");
    let (app, _) = signer
        .sign_app(
            PathBuf::from("Input.ipa").canonicalize()?,
            Some(team),
            Some(|_: f32| async {}),
            None,
            None,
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
    let mut extensions = json!({});
    let mut count = 0;
    if app.join("PlugIns").exists() {
        for item in std::fs::read_dir(app.join("PlugIns"))? {
            let path = item?.path();
            if path.extension().is_some_and(|e| e == "appex") {
                count += 1;
                let (rights, _, date, cert) = validate(&path, &bid, &tid, udid, min)?;
                if cert != fingerprint {
                    bail!("extension certificate")
                }
                extensions[field(&rights, "application-identifier")?] =
                    serde_json::to_value(&rights)?;
                expiry = expiry.min(date);
            }
        }
    }
    if mode == "renew"
        && (req["fingerprint"] != fingerprint || req["extensionRights"] != extensions)
    {
        bail!("signing drift")
    }
    result["fingerprint"] = json!(fingerprint);
    result["extensionRights"] = extensions;
    if result["extensions"] != count
        || before.as_ref().is_some_and(|b| b.1 != ent)
        || read(&d, &bid).await? != before
    {
        bail!("installation changed")
    }
    step("write");
    // Installation Proxy can close Wi-Fi before its final status arrives.
    // Never replay a write. Confirm the exact signed profile on the device.
    let receipt = if before.is_some() {
        isideload::sideload::install::upgrade_app(&d, &app, |_| {}).await
    } else {
        isideload::sideload::install::install_app(&d, &app, |_| {}).await
    };
    step(if receipt.is_ok() {
        "after"
    } else {
        "reconcile"
    });
    let mut confirmed = None;
    for delay in [6, 8, 12] {
        tokio::time::sleep(Duration::from_secs(delay)).await;
        let Ok(Ok(Some((path, actual, build)))) =
            tokio::time::timeout(Duration::from_secs(45), read(&d, &bid)).await
        else {
            continue;
        };
        if ent != actual || result["build"] != build || before.as_ref().is_some_and(|b| b.0 == path)
        {
            continue;
        }
        if tokio::time::timeout(Duration::from_secs(30), verify_profile(&d, &uuid))
            .await
            .is_ok_and(|r| r.is_ok())
        {
            confirmed = Some(path);
            break;
        }
    }
    let path = confirmed.ok_or_else(|| report!("unverified"))?;
    result["ent"] = serde_json::to_value(ent)?;
    result["path"] = json!(path);
    result["expires"] = json!(expiry);
    result["profile"] = json!(uuid);
    Ok(result)
}
async fn verify_profile(d: &impl IdeviceProvider, id: &str) -> Result<(), Report> {
    let mut mis = MisagentClient::connect(d).await?;
    tokio::time::sleep(Duration::from_millis(800)).await;
    if id.len() != 36
        || !mis
            .copy_all()
            .await?
            .iter()
            .any(|p| p.windows(id.len()).any(|s| s == id.as_bytes()))
    {
        bail!("missing profile")
    }
    Ok(())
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
