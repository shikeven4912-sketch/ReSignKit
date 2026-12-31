// Readback never signs, uploads, installs or chooses a profile by date.
use super::*;
use apple_codesign_quick::ProvisioningProfile;

pub type Installed = (String, P, String, String, bool, String);
#[derive(Clone, Copy)]
pub enum ReadKind<'a> {
    Preflight(Option<&'a str>),
    App,
    Profiles,
}
pub fn preflight(req: &J) -> ReadKind<'_> {
    ReadKind::Preflight(
        (req["expires"].as_u64().unwrap_or_default() > 0)
            .then(|| req["profile"].as_str().unwrap_or("")),
    )
}
pub fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
pub fn proof(path: &Path, uuid: &str, expiry: u64) -> Result<J, Report> {
    let blob = std::fs::read(path.join("embedded.mobileprovision"))?;
    Ok(json!({"uuid":uuid,"expires":expiry,"digest":digest(&blob)}))
}
pub fn checkpoint(candidate: &J) -> Result<(), Report> {
    step("checkpoint");
    let id = candidate["transaction"]
        .as_str()
        .filter(|s| s.len() == 36)
        .ok_or_else(|| report!("missing transaction"))?;
    println!("PREPARED {candidate}");
    std::io::stdout().flush()?;
    if line()?.trim() != format!("COMMIT {id}") {
        bail!("no durable acknowledgement")
    }
    Ok(())
}

fn parsed(bytes: &[u8]) -> Option<P> {
    ProvisioningProfile::parse(bytes)
        .ok()
        .map(|p| P::Dictionary(p.plist().clone()))
}
pub fn find_profile<'a>(profiles: &'a [Vec<u8>], uuid: &str) -> Option<(&'a [u8], P)> {
    select_profile(profiles, uuid, parsed)
}
fn select_profile<'a>(
    profiles: &'a [Vec<u8>],
    uuid: &str,
    decode: impl Fn(&[u8]) -> Option<P>,
) -> Option<(&'a [u8], P)> {
    if uuid.len() != 36 {
        return None;
    }
    let mut found = None;
    for raw in profiles {
        let Some(p) = decode(raw) else { continue };
        if field(&p, "UUID").ok() == Some(uuid) {
            if found.is_some() {
                return None;
            }
            found = Some((raw.as_slice(), p))
        }
    }
    found
}
fn cert_matches(raw: &[u8], fingerprint: &str, signer: &str) -> bool {
    if digest(raw) != fingerprint {
        return false;
    }
    let Ok((_, cert)) = x509_parser::parse_x509_certificate(raw) else {
        return false;
    };
    cert.subject()
        .iter_common_name()
        .filter_map(|n| n.as_str().ok())
        .any(|name| digest(name.as_bytes()) == signer)
}
fn right_id(ent: &J, id: &str, team: &str) -> bool {
    ent["application-identifier"] == id && ent["com.apple.developer.team-identifier"] == team
}
fn profile_ok(p: &P, id: &str, expected: &J, signer: &str, expiry: Option<u64>) -> bool {
    let Some(d) = p.as_dictionary() else {
        return false;
    };
    let device = expected["device"].as_str().unwrap_or_default();
    let fingerprint = expected["fingerprint"].as_str().unwrap_or_default();
    let team = expected["team"].as_str().unwrap_or_default();
    let has = |k: &str, v: &str| {
        d.get(k)
            .and_then(P::as_array)
            .is_some_and(|a| a.iter().any(|s| s.as_string() == Some(v)))
    };
    let date = d
        .get("ExpirationDate")
        .and_then(P::as_date)
        .and_then(|t| SystemTime::from(t).duration_since(UNIX_EPOCH).ok())
        .map(|t| t.as_secs());
    has("ProvisionedDevices", device)
        && has("TeamIdentifier", team)
        && date.is_some()
        && (expiry.is_none() || date == expiry)
        && d.get("Entitlements")
            .and_then(P::as_dictionary)
            .and_then(|e| e.get("application-identifier"))
            .and_then(P::as_string)
            == Some(id)
        && d.get("DeveloperCertificates")
            .and_then(P::as_array)
            .is_some_and(|a| {
                a.iter()
                    .filter_map(P::as_data)
                    .any(|c| cert_matches(c, fingerprint, signer))
            })
}
fn ids(expected: &J) -> Option<Vec<String>> {
    let team = expected["team"].as_str()?;
    let main = format!("{team}.{}.{team}", expected["source"].as_str()?);
    if !right_id(&expected["ent"], &main, team) {
        return None;
    }
    let mut out = vec![main.clone()];
    let ext = expected["extensionRights"].as_object()?;
    if expected["extensions"].as_u64()? != ext.len() as u64 {
        return None;
    }
    for (id, ent) in ext {
        if !id.starts_with(&format!("{main}.")) || !right_id(ent, id, team) {
            return None;
        }
        out.push(id.clone());
    }
    Some(out)
}
fn matches_profiles(expected: &J, signer: &str, profiles: &[Vec<u8>]) -> bool {
    match_set(expected, |id, uuid, expiry, hash| {
        let Some((raw, p)) = find_profile(profiles, uuid) else {
            return false;
        };
        hash == digest(raw) && profile_ok(&p, id, expected, signer, Some(expiry))
    })
}
fn match_set(expected: &J, verify: impl Fn(&str, &str, u64, &str) -> bool) -> bool {
    let Some(ids) = ids(expected) else {
        return false;
    };
    let Some(proofs) = expected["proofs"].as_object() else {
        return false;
    };
    if proofs.len() != ids.len() {
        return false;
    }
    let mut min = u64::MAX;
    for (i, id) in ids.iter().enumerate() {
        let Some(item) = proofs.get(id) else {
            return false;
        };
        let Some(uuid) = item["uuid"].as_str() else {
            return false;
        };
        let Some(date) = item["expires"].as_u64() else {
            return false;
        };
        if i == 0 && expected["profile"] != uuid {
            return false;
        }
        let Some(hash) = item["digest"].as_str() else {
            return false;
        };
        if !verify(id, uuid, date, hash) {
            return false;
        }
        min = min.min(date);
    }
    expected["expires"] == min
}
pub(super) fn match_app(expected: &J, app: &Installed) -> Result<(), &'static str> {
    if app.0.is_empty() || !app.4 {
        return Err("validation_missing");
    }
    if expected["build"] != app.2 || expected["version"] != app.3 {
        return Err("build_mismatch");
    }
    if serde_json::to_value(&app.1).ok().as_ref() != Some(&expected["ent"])
        || ids(expected).is_none()
    {
        return Err("rights_mismatch");
    }
    Ok(())
}
async fn snapshot(req: &J, bid: &str) -> Result<(Installed, Vec<Vec<u8>>, Option<String>), Report> {
    step("read_device");
    let (app,profiles,host,_)=bridge::read(req,bid).await?;
    Ok((app.ok_or_else(|| report!("missing app"))?,profiles,Some(host)))
}
fn binding(req: &J, expected: &J) -> bool {
    ["device", "team", "source", "sha", "transaction"]
        .iter()
        .all(|&k| req[k].as_str().is_some_and(|s| !s.is_empty()) && req[k] == expected[k])
}
pub async fn confirm(req: &J, expected: &J, delays: &[u64]) -> Result<J, Report> {
    if !binding(req, expected)
        || expected.get("oldPath").is_none()
        || (req["path"].is_string() && req["path"] != expected["oldPath"])
    {
        step("proof_mismatch");
        bail!("transaction mismatch")
    }
    let bid = format!(
        "{}.{}",
        req["source"].as_str().unwrap(),
        req["team"].as_str().unwrap()
    );
    for (index, delay) in delays.iter().enumerate() {
        step(&format!("review_{}", index + 1));
        tokio::time::sleep(Duration::from_secs(*delay)).await;
        let Ok((app, profiles, host)) = snapshot(req, &bid).await else {
            continue;
        };
        if let Err(reason) = match_app(expected, &app) {
            step(reason);
            continue;
        }
        if expected["oldPath"] == app.0 || req["path"] == app.0 {
            step("old_install");
            continue;
        }
        if !matches_profiles(expected, &app.5, &profiles) {
            step("proof_mismatch");
            continue;
        }
        let mut record = expected.clone();
        record["path"] = json!(app.0);
        if let Some(host) = host {
            record["lastAddress"] = json!(host)
        }
        step("verified");
        return Ok(record);
    }
    bail!("unverified")
}

// Recovery requires a trusted copy of the exact previously signed bundle.
// No developer login or signing operations are used.
fn signed_copy(req: &J, path: &Path, bid: &str) -> Result<J, Report> {
    step("signed_copy");
    if !path.is_absolute() || path.extension().is_none_or(|x| x != "app") || path.is_symlink() {
        bail!("invalid copy")
    }
    tool(
        "/usr/bin/codesign",
        &["--verify", "--deep", "--strict"],
        path,
    )?;
    let info = P::from_file(path.join("Info.plist"))?;
    if req["build"] != field(&info, "CFBundleVersion")?
        || req["version"] != field(&info, "CFBundleShortVersionString").unwrap_or("?")
    {
        bail!("wrong version")
    }
    let team = req["team"].as_str().unwrap_or("");
    let udid = req["device"].as_str().unwrap_or("");
    let mut expected = req.clone();
    let mut proofs = json!({});
    let mut paths = vec![path.to_path_buf()];
    if path.join("PlugIns").exists() {
        for entry in std::fs::read_dir(path.join("PlugIns"))? {
            let p = entry?.path();
            if p.extension().is_some_and(|s| s == "appex") {
                paths.push(p)
            }
        }
    }
    let mut expiry = u64::MAX;
    for (i, p) in paths.iter().enumerate() {
        let (ent, uuid, date, fp) = validate(
            p,
            bid,
            team,
            udid,
            now().max(req["expires"].as_u64().unwrap_or(0)),
        )?;
        let id = field(&ent, "application-identifier")?;
        let wanted = if i == 0 {
            &req["ent"]
        } else {
            &req["extensionRights"][id]
        };
        if req["fingerprint"] != fp
            || *wanted != serde_json::to_value(&ent)?
            || proofs.get(id).is_some()
        {
            bail!("different signed copy")
        }
        if i == 0 {
            expected["profile"] = json!(uuid)
        }
        proofs[id] = proof(p, &uuid, date)?;
        expiry = expiry.min(date);
    }
    expected["expires"] = json!(expiry);
    expected["proofs"] = proofs;
    expected["oldPath"] = req["path"].clone();
    expected["signedAt"] = J::Null;
    expected.as_object_mut().unwrap().remove("signedCopy");
    expected.as_object_mut().unwrap().remove("hints");
    Ok(expected)
}
pub async fn check(req: &J, recover: bool) -> Result<J, Report> {
    for key in ["team", "device", "source"] {
        if req[key].as_str().is_none_or(str::is_empty) {
            bail!("missing state")
        }
    }
    let tid = req["team"].as_str().unwrap();
    let bid = format!("{}.{tid}", req["source"].as_str().unwrap());
    if let Some(candidate) = req.get("verification") {
        return confirm(req, candidate, &[0, 3, 8]).await;
    }
    if recover {
        let signed = signed_copy(
            req,
            Path::new(req["signedCopy"].as_str().unwrap_or("")),
            &bid,
        )?;
        return confirm(req, &signed, &[0, 3]).await;
    }
    for delay in [0, 3, 8] {
        tokio::time::sleep(Duration::from_secs(delay)).await;
        let Ok((app, profiles, host)) = snapshot(req, &bid).await else {
            continue;
        };
        if let Err(reason) = match_app(req, &app) {
            step(reason);
            bail!("different install")
        }
        if req["path"] != app.0 {
            // Surface observations without inferring which of several profiles was embedded.
            let covered = ids(req).unwrap().iter().all(|id| {
                profiles
                    .iter()
                    .filter_map(|b| parsed(b))
                    .any(|p| profile_ok(&p, id, req, &app.5, None))
            });
            step(if covered {
                "legacy_path"
            } else {
                "proof_mismatch"
            });
            bail!("path changed")
        }
        let ok = if req.get("proofs").is_some() {
            matches_profiles(req, &app.5, &profiles)
        } else {
            find_profile(&profiles, req["profile"].as_str().unwrap_or(""))
                .is_some_and(|(_, p)| profile_ok(&p, &format!("{tid}.{bid}"), req, &app.5, None))
        };
        if ok {
            step("verified");
            return Ok(json!({"host":host}));
        }
        step("proof_mismatch");
    }
    bail!("readback failed")
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAIN: &str = "T.org.example.app.T";
    const EXT: &str = "T.org.example.app.T.widget";
    const OLD: &str = "00000000-0000-0000-0000-000000000001";
    const NEW: &str = "00000000-0000-0000-0000-000000000002";
    const OTHER: &str = "00000000-0000-0000-0000-000000000003";
    fn rights(id: &str) -> J {
        json!({"application-identifier":id,"com.apple.developer.team-identifier":"T",
            "com.apple.developer.kernel.increased-memory-limit":true})
    }
    fn expected() -> J {
        json!({"source":"org.example.app","team":"T","device":"target","version":"1.0","build":"4",
          "ent":rights(MAIN),"extensions":1,"extensionRights":{(EXT):rights(EXT)},
          "profile":NEW,"expires":900,"transaction":"operation","sha":"ipa-hash",
          "proofs":{(MAIN):{"uuid":NEW,"expires":1000,"digest":"main"},(EXT):{"uuid":OTHER,"expires":900,"digest":"ext"}}})
    }
    #[test]
    fn exact_uuid_only_not_order_or_substring() {
        let decode = |data: &[u8]| {
            let mut p = plist::Dictionary::new();
            p.insert("UUID".into(), std::str::from_utf8(data).ok()?.into());
            Some(P::Dictionary(p))
        };
        let mut all = vec![
            NEW.as_bytes().to_vec(),
            OLD.as_bytes().to_vec(),
            format!("extra-{NEW}").into_bytes(),
        ];
        for _ in 0..2 {
            assert_eq!(select_profile(&all, NEW, decode).unwrap().0, NEW.as_bytes());
            assert!(select_profile(&all, OTHER, decode).is_none());
            all.reverse();
        }
        all.push(NEW.as_bytes().to_vec());
        assert!(select_profile(&all, NEW, decode).is_none());
    }
    #[test]
    fn exact_main_and_extension_proof_required() {
        let valid = |id: &str, u: &str, e: u64, h: &str| {
            (id, u, e, h) == (MAIN, NEW, 1000, "main") || (id, u, e, h) == (EXT, OTHER, 900, "ext")
        };
        assert!(match_set(&expected(), valid));
        for (path, v) in [
            ("/expires", json!(1000)),
            ("/profile", json!(OLD)),
            ("/extensions", json!(0)),
            ("/proofs/T.org.example.app.T.widget/digest", json!("other")),
            ("/proofs/T.org.example.app.T/uuid", json!(OLD)),
            (
                "/extensionRights/T.org.example.app.T.widget/application-identifier",
                json!(MAIN),
            ),
        ] {
            let mut data = expected();
            *data.pointer_mut(path).unwrap() = v;
            assert!(!match_set(&data, valid));
        }
        let mut data = expected();
        data["proofs"].as_object_mut().unwrap().remove(EXT);
        assert!(!match_set(&data, valid));
    }
    #[test]
    fn cannot_replay_on_another_device_team_archive_or_transaction() {
        let data = expected();
        assert!(binding(&data, &data));
        for key in ["source", "device", "team", "sha", "transaction"] {
            let mut other = data.clone();
            other[key] = json!("other");
            assert!(!binding(&data, &other));
        }
    }
    #[test]
    fn installed_validation_and_memory_are_mandatory() {
        let data = expected();
        let mut app = (
            "new".into(),
            serde_json::from_value::<P>(rights(MAIN)).unwrap(),
            "4".into(),
            "1.0".into(),
            true,
            "signer".into(),
        );
        assert_eq!(match_app(&data, &app), Ok(()));
        app.4 = false;
        assert_eq!(match_app(&data, &app), Err("validation_missing"));
        app.4 = true;
        app.2 = "5".into();
        assert_eq!(match_app(&data, &app), Err("build_mismatch"));
        app.2 = "4".into();
        app.1.as_dictionary_mut().unwrap().remove(MEMORY[0]);
        assert_eq!(match_app(&data, &app), Err("rights_mismatch"));
    }
}
