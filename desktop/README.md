# ReSignKit for macOS

[简体中文](README.zh-CN.md) · Experimental preview for Apple silicon and macOS 14+. The SwiftUI interface is in Simplified Chinese. The bundled engine runs without Python, developer tools, AltStore, AltServer or iLoader. This build is ad hoc signed and has no Developer ID signature or notarization. Gatekeeper may block it on another Mac.

1. Extract the ZIP, move the app to Applications and launch it. Under 账户与设备, sign in with your Apple ID and enter the trusted-device code locally. Authentication uses Apple and the third-party Anisette service mac-ani.jkcoxson.com. Check the first returned team before proceeding. Error -20970 can still occur.
2. Pair an unlocked device via USB in Finder. Enable Wi-Fi visibility and Developer Mode as required. After an initial USB discovery the app remembers device IDs and uses Bonjour to locate paired devices. Search with 搜索设备, select the device and optionally supply a private IPv4 address or hostname for fallback when discovery fails.
3. Back up data and disable competing renewals. Drop a trusted IPA you can legally sign into 我的应用. Review the package and extensions, then confirm 安装或升级. The destination ID appends a dot and team ID. A matching installation uses Upgrade and can interrupt the app. A different ID can produce a separate installation without migrating data. Follow device prompts to trust the developer.
4. Signing reuses a matching ReSignKit private key and certificate. Confirmed installation can request a certificate, register the device, IDs and group, configure capabilities and obtain profiles. Extensions need separate IDs. Special apps needing credential injection and nested apps are unsupported. Some capabilities and data access may change. No certificate is revoked.
5. Enable 自动续签 and notifications if desired. Login launch is optional. Keep the Mac awake and logged in with the app running. Closing the window leaves the menu bar active. Every 15 minutes one eligible app within 72 hours of expiry can be upgraded. Renewal can update developer resources but cannot request a new certificate. 立即续签 attempts an immediate device write. 回查 compares the installation with saved state. Remaining time uses the earliest locally recorded expiry.
6. Even an offline failure pauses that target. Check device state, reauthenticate if necessary and resume manually. Stop management and reimport after a separate installation change. Clearing the session keeps signing keys, Anisette and local files. See [security notes](../SECURITY.md).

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
