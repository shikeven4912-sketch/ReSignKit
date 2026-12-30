use isideload::{
    anisette::remote_v3::{ANISETTE_STATE_KEY, RemoteV3AnisetteProvider},
    auth::apple_account::{AppleAccount, TwoFactorCallbackParams, TwoFactorCallbackResponse},
    dev::developer_session::DeveloperSession,
    sideload::{
        SideloaderBuilder,
        builder::{ExtensionsBehavior, ExtensionsBehaviorSelection, MaxCertsBehavior},
        cert_identity::CertificateIdentity,
    },
    util::{
        callbacks::{ExtensionsBehaviorCallbackBox, MaxCertsCallbackBox},
        keyring_storage::KeyringStorage,
        storage::SideloadingStorage,
    },
};
use rootcause::prelude::*;
use std::{env, path::PathBuf};
use zeroize::Zeroizing;
struct Locked;
impl SideloadingStorage for Locked {
    fn retrieve(&self, k: &str) -> Result<Option<String>, Report> {
        if k != ANISETTE_STATE_KEY && !k.ends_with("/key") {
            bail!("unexpected key")
        }
        KeyringStorage::new("iloader".into()).retrieve(k)
    }
    fn store(&self, _: &str, _: &str) -> Result<(), Report> {
        bail!("readonly")
    }
    fn delete(&self, _: &str) -> Result<bool, Report> {
        bail!("readonly")
    }
}
fn step(s: &str) {
    println!("STAGE {s}")
}
async fn process() -> Result<(), Report> {
    let mode = env::args().nth(1).unwrap_or_default();
    if !matches!(
        mode.as_str(),
        "check" | "sign" | "login" | "cached-check" | "status" | "clear"
    ) {
        bail!("invalid mode")
    }
    let team = env::args().nth(2).unwrap_or_default();
    let serial = env::args().nth(3).unwrap_or_default();
    if team.len() != 10 || serial.is_empty() {
        bail!("missing reference")
    }
    let data = PathBuf::from(env::var("HOME")?)
        .join("Library/Application Support/me.nabdev.iloader/data.json");
    let conf: serde_json::Value = serde_json::from_slice(&std::fs::read(data)?)?;
    let ids = conf["ids"].as_array().ok_or_else(|| report!("no id"))?;
    if ids.len() != 1
        || conf["anisetteServer3-1"]
            .as_str()
            .unwrap_or("mac-ani.jkcoxson.com")
            != "mac-ani.jkcoxson.com"
    {
        bail!("configuration")
    }
    let email = ids[0].as_str().ok_or_else(|| report!("invalid id"))?;
    step("keychain");

    let cache = keyring::Entry::new(
        "org.resignkit.xcode.v1",
        &format!("{}:{}", team, email.to_lowercase()),
    )?;
    type Ticket = (isideload::auth::apple_account::AppToken, String);
    if mode == "clear" {
        match cache.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => (),
            Err(e) => return Err(e.into()),
        }
        step("cleared");
        return Ok(());
    }
    let only = mode == "cached-check";
    let saved: Option<Ticket> = {
        match cache.get_password() {
            Ok(raw) => Some(serde_json::from_str(&Zeroizing::new(raw))?),
            Err(keyring::Error::NoEntry) => None,
            Err(e) => {
                step("cache_access_failed");
                return Err(e.into());
            }
        }
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let mut ticket = None;
    if let Some((token, id)) = saved {
        let expiry = unix_seconds(token.expiry);
        if mode == "status" {
            println!("STAGE lifetime_seconds {}", expiry.saturating_sub(now));
        }
        if expiry > now + 120 {
            ticket = Some((token, id))
        } else {
            step("cache_expired")
        }
    }
    if mode == "status" {
        step(if ticket.is_some() {
            "available"
        } else {
            "missing_or_expired"
        });
        return Ok(());
    }
    if Locked.retrieve(ANISETTE_STATE_KEY)?.is_none() {
        bail!("no existing state")
    }
    if only && ticket.is_none() {
        bail!("no valid session")
    }
    // Keep the upstream client metadata. Never read a physical serial number.
    let provider = RemoteV3AnisetteProvider::default_provider()?
        .set_serial_number("0".into())
        .set_storage(Box::new(Locked))
        .set_url("https://mac-ani.jkcoxson.com");
    let mut account = AppleAccount::builder(&email.to_lowercase())
        .anisette_provider(provider)
        .err_429_retries(Some(0))
        .build()
        .await?;
    let mut accepted = None;
    if let Some((token, id)) = ticket {
        step("cache_probe");
        let mut candidate = DeveloperSession::new(
            token,
            id,
            account.grandslam_client.clone(),
            account.anisette_generator.clone(),
        );
        use isideload::dev::developer_session::TeamsApi;
        match candidate.list_teams().await {
            Ok(teams) => {
                if !teams.iter().any(|t| t.team_id == team) {
                    bail!("team mismatch")
                }
                step("cache_hit");

                accepted = Some(candidate);
            }
            Err(e) => {
                let reason = format!("{e:?}").to_lowercase();
                if !allow_fallback(only, &reason) {
                    step("cache_probe_failed");
                    return Err(e.into());
                }
                step("cache_rejected");
            }
        }
    }
    let fresh = accepted.is_none();
    let session = if let Some(session) = accepted {
        session
    } else {
        if only {
            bail!("cached check failed")
        }
        let password = Zeroizing::new(keyring::Entry::new("iloader", email)?.get_password()?);
        step("authentication");
        let interactive = mode == "login";
        account
            .login(
                &password,
                move |params: TwoFactorCallbackParams| async move {
                    step("two_factor_required");
                    if !interactive || params.last_error.is_some() || params.unknown {
                        return Ok(TwoFactorCallbackResponse::Abort);
                    }
                    let out = std::process::Command::new("/usr/bin/python3")
                        .args([
                            "-I",
                            "-c",
                            "import getpass,warnings;warnings.simplefilter('error');print(getpass.getpass('Apple verification code: '))",
                        ])
                        .output()?;
                    let code = Zeroizing::new(String::from_utf8(out.stdout)?);
                    if !out.status.success()
                        || code.trim().len() != 6
                        || !code.trim().bytes().all(|b| b.is_ascii_digit())
                    {
                        return Ok(TwoFactorCallbackResponse::Abort);
                    }
                    Ok(TwoFactorCallbackResponse::SubmitCode(code.trim().into()))
                },
            )
            .await?;
        drop(password);
        step("team");
        DeveloperSession::from_account(&mut account).await?
    };
    if !fresh {
        step("team")
    }
    let payload = Zeroizing::new(serde_json::to_string(&(&session.token, &session.adsid))?);
    let mut signer = SideloaderBuilder::<MaxCertsCallbackBox, ExtensionsBehaviorCallbackBox>::new(
        session,
        email.to_lowercase(),
    )
    .machine_name("iloader".into())
    .storage(Box::new(Locked))
    .extensions_behavior(ExtensionsBehaviorSelection::Fixed(
        ExtensionsBehavior::ReuseMain,
    ))
    .max_certs_behavior(MaxCertsBehavior::Error)
    .build();
    let t = signer.get_team().await?;
    if t.team_id != team {
        bail!("team mismatch")
    }
    step("identity");
    let cert = CertificateIdentity::retrieve::<MaxCertsCallbackBox>(
        "iloader",
        &email.to_lowercase(),
        signer.get_dev_session(),
        &t,
        &Locked,
        &MaxCertsBehavior::Error,
    )
    .await?;
    if !serial.split(',').any(|s| s == cert.get_serial_number()) {
        bail!("certificate mismatch")
    }
    step("matched");
    if fresh {
        cache.set_password(&payload)?;
        step("cache_saved");
    }
    if mode == "sign" {
        let ipa = PathBuf::from("Input.ipa").canonicalize()?;
        let (bundle, special) = signer
            .sign_app(ipa, Some(t), Some(|_: f32| async {}), None, None)
            .await?;
        if special.is_some() || bundle.extension().and_then(|s| s.to_str()) != Some("app") {
            bail!("unexpected bundle")
        }
        step("signed");
    }
    Ok(())
}
#[tokio::main(flavor = "current_thread")]
async fn main() {
    std::panic::set_hook(Box::new(|p| {
        if let Some(l) = p.location() {
            println!(
                "STOP {}:{}",
                l.file().rsplit('/').next().unwrap_or("unknown"),
                l.line()
            );
        }
    }));
    let _ = rustls::crypto::ring::default_provider().install_default();
    let _ = isideload::init();
    if let Err(e) = process().await {
        let err = format!("{e:?}");
        for safe in [
            "-20970",
            "-22410",
            "timeout",
            "Missing provisioned state",
            "Existing identity required",
            "Existing key required",
            "certificate mismatch",
            "team mismatch",
            "Manual iLoader refresh needed",
            "readonly",
            "Failed to download provisioning profile",
        ] {
            if err.contains(safe) {
                step(safe)
            }
        }
        std::process::exit(1)
    }
}

fn unix_seconds(raw: u64) -> u64 {
    if raw > 100_000_000_000 {
        raw / 1000
    } else {
        raw
    }
}

// Never treat transport failures as an invitation to submit the password.
fn allow_fallback(cache_only: bool, reason: &str) -> bool {
    !cache_only
        && [
            "session has expired",
            "session expired",
            "invalid session",
            "invalid token",
            "token expired",
            "401 unauthorized",
        ]
        .iter()
        .any(|x| reason.contains(x))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_token_expiry() {
        assert_eq!(unix_seconds(1800000000000), 1800000000);
        assert_eq!(unix_seconds(1800000000), 1800000000);
    }
    #[test]
    fn cached_check_never_signs_in() {
        assert!(!allow_fallback(true, "session has expired"));
        assert!(allow_fallback(false, "session has expired"));
    }
    #[test]
    fn transport_failure_stops() {
        for message in [
            "timeout",
            "dns failure",
            "429 too many requests",
            "service unavailable",
        ] {
            assert!(!allow_fallback(false, message));
        }
    }
}
