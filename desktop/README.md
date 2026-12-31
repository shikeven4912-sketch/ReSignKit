# ReSignKit for macOS

**Install ReSignKit on your Mac only.** Unlike AltStore Classic, ReSignKit requires no companion app on your iPhone or iPad, so it uses no sideloaded app slot of its own. Your Mac handles automatic renewal. Keep it awake, signed in and running ReSignKit, with your paired device reachable over Wi-Fi or USB.

[简体中文](README.zh-CN.md) · Experimental preview for Apple silicon and macOS 14+. The SwiftUI interface is in Simplified Chinese. The bundled engine runs without Python, developer tools, AltStore, AltServer or iLoader. This build is ad hoc signed and has no Developer ID signature or notarization. Gatekeeper may block it on another Mac.

1. Extract the ZIP, move the app to Applications and launch it. Under 账户与设备, sign in with your Apple ID and enter the trusted-device code locally. Authentication uses Apple and the third-party Anisette service mac-ani.jkcoxson.com. Check the first returned team before proceeding. Error -20970 can still occur.
2. Pair an unlocked device via USB in Finder. Enable Wi-Fi visibility and Developer Mode as required. After an initial USB discovery the app remembers device IDs and uses Bonjour to locate paired devices. Search with 搜索设备, select the device and optionally supply a private IPv4 address or hostname for fallback when discovery fails.
3. Back up data and disable competing renewals. Drop a trusted IPA you can legally sign into 我的应用. Review the package and extensions, then confirm 安装或升级. The destination ID appends a dot and team ID. A matching installation uses Upgrade and can interrupt the app. A different ID can produce a separate installation without migrating data. Follow device prompts to trust the developer.
4. Signing reuses a matching ReSignKit private key and certificate. Confirmed installation can request a certificate, register the device, IDs and group, configure capabilities and obtain profiles. Extensions need separate IDs. Special apps needing credential injection and nested apps are unsupported. Some capabilities and data access may change. No certificate is revoked.
5. Enable 自动续签 and notifications if desired. Login launch is optional. Keep the Mac awake and logged in with the app running. Closing the window leaves the menu bar active. Every 15 minutes one eligible app within 72 hours of expiry can be upgraded. Renewal can update developer resources but cannot request a new certificate. 立即续签 attempts an immediate device write. 回查 compares the installation with saved state. Remaining time uses the earliest locally recorded expiry.
6. Transient connectivity failures before submission retain the pause setting. Scheduled checks and `renew --due` back off for 15, 30, 60 and then 120 minutes. Mismatches and uncertain writes pause the target. Check device state, reauthenticate if necessary and resume manually. Stop management and reimport after a separate installation change. Clearing the session keeps signing keys, Anisette and local files. See [security notes](../SECURITY.md).

## Account limits

The Apple connectivity test checks only the login service lookup. An ad hoc signed engine update may trigger another Keychain prompt. Only trust a verified build. The account panel lists iOS-specific development certificates, excluding general Apple Development identities, and shows App ID quota when provided. Certificates can sign multiple applications. [Personal Team limits](https://developer.apple.com/support/compare-memberships/) include three apps per device and ten App IDs. Extensions may consume extra IDs. Uninstalling an app does not resolve certificate error 7460. Revocation can affect other devices.

## Developer build

Use a trusted private checkout on Apple silicon with Swift 6.3 command line tools, current stable Rust and Python 3. From this directory run the following.

```sh
bash package.sh
bash scripts/smoke.sh
```

On first use the package script verifies isideload 1.0.2 and idevice 0.1.68 against pinned archive digests. It applies desktop.patch and pairing.patch. The latter checks the device certificate against the Finder pairing record and verifies handshake signatures. The engine keeps a heartbeat active during Wi-Fi operations. Use a fresh checkout when changing the patch. The CLI vendor tree is independent. Outputs in dist include the app and ZIP. The engine uses the Cargo development profile. Before external distribution audit dependency notices, sign both executables with Developer ID and notarize the bundle.

The smoke test checks ZIP extraction, signatures and synthetic archives, then runs the real Swift model in a temporary test bundle against the bundled helper. Launch and UI checks used a restricted environment on a development Mac. Trusted-device sign-in, session reuse, certificate issuance, installation and wireless in-place renewal were exercised on one Mac and iPad with an independent test app. The first upgrade lost its final receipt and was verified separately. The final bundle passed a GUI-triggered Wi-Fi upgrade and independent device readback. The current engine checks device state after an interrupted receipt without replaying the write. Fresh Macs, unattended multi-day operation, extensions, notifications and login launch remain unverified.

## Command line in 0.3.0

Run `/Applications/ReSignKit.app/Contents/Helpers/resignkit --help` without opening a window. Keep the bundle intact. A symlink in a directory on PATH also works. The CLI shares the GUI library, Keychain and operation lock. The GUI refreshes external changes when idle. macOS may prompt for Keychain access.

```sh
export PATH="/Applications/ReSignKit.app/Contents/Helpers:$PATH"
resignkit status
resignkit devices
resignkit apps --json
resignkit check
resignkit logs
```

- Use interactive `login` for hidden Apple ID, password and verification code entry. Never pass credentials in arguments. See the provider disclosure above. Use `logout` to clear the ticket, `probe` to test lookup, and `certificates` to list iOS signing certificates. Local status does not verify a token.
- `inspect FILE.ipa` only inspects the archive. `install FILE.ipa --device ID --yes` authorizes resource registration, certificate creation if required and device installation or upgrade. Verify the short device ID and back up first.
- `renew APP` targets a short app ID or unique source bundle ID, even if paused. Success resumes the target. `renew --all` skips paused apps and `renew --due` also limits renewal to the 72-hour window. Both are explicit one-shot operations independent of the global timer setting. A batch stops on the first error. The menu bar process still owns scheduling. Use `pause APP` or `resume APP` to change per-app state.
- Renewal requires more than five minutes of additional validity. Early attempts show a retry time and preserve pause state. Exit codes are 0 success, 1 operation failure, 2 invalid input or selection, 3 busy or unavailable library and 4 early renewal. Add `--json` for scripts. Keep app metadata private.
- After packaging run `python3 test_cli.py` for isolated CLI tests.

## Memory entitlements in 0.4.0

Use the import controls or run `resignkit memory APP --memory-limit on --virtual-address off`. Either option also works with `install`. The app list saves changes per team, device and app for the next manual or automatic renewal. Inherit uses the saved choice, then the existing signature, or the IPA and profile for a new install. Only the main executable can change these two rights. Missing grants block installation. Available memory depends on device and OS. Compare requested values with the last verified Active fields in `resignkit --json apps`.

## Wi-Fi checks in 0.4.1

Checks run locally without Apple account access. Failed system routes fall back to saved addresses for the same device and Bonjour. Each connection verifies pairing and device identity. Before transfer the engine verifies the original installation again. After submission it only retries reads, checking path, build, rights and the new profile. Lock-screen read access does not guarantee installation access.

## 0.4.2 App groups during upgrades

When upgrading or renewing an installed app with readable main entitlements and no app-group key, the signer omits the sole default group generated for that main bundle. Fresh installs, existing groups, custom or multiple groups and extensions retain their previous behavior. Full post-sign entitlement checks still reject unexpected changes. Run `cargo test --locked` after packaging to exercise these cases.

## 0.4.3 Transfer and activity history

The engine packages upgrades before opening a fresh verified connection. It checks file service readiness and available space, with one reconnect before upload. After submission only readback is retried. Confirmation in progress is separate from the final outcome.

The GUI and `resignkit logs` retain 60 local entries. New records include timestamps to the second, trigger source, operation ID, relevant display name and transfer or receipt details. CLI due checks identify the command, not who launched it. Review app names before sharing logs.

## 0.4.4 Menu bar

Closing the main window hides the Dock icon and keeps the menu bar app running. Use the circular arrows and choose 显示 ReSignKit to reopen the window. If a menu bar manager hides the icon, mark ReSignKit as always visible. Minimizing keeps the Dock icon. Quitting stops background checks.
