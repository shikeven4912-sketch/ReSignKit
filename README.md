# ReSignKit

**Install ReSignKit on your Mac only.** Unlike AltStore Classic, ReSignKit requires no companion app on your iPhone or iPad, so it uses no sideloaded app slot of its own. Your Mac handles automatic renewal. Keep it awake, signed in and running ReSignKit, with your paired device reachable over Wi-Fi or USB.

[Download ReSignKit Py 0.4.9 for Apple Silicon · macOS 14+](https://github.com/shikeven4912-sketch/ReSignKit/releases/download/v0.4.9-py1-afc.1/ReSignKit-Py-0.4.9-py1-afc.1.zip) · [简体中文](README.zh-CN.md)

## Desktop preview

[Standalone Mac app and setup](desktop/README.md) · The instructions below apply to the original CLI only.

[ReSignKit Py Wi-Fi upload recovery](python/README.md) · [Shadowrocket troubleshooting (中文)](python/Shadowrocket.md)

## CLI

[简体中文](README.zh-CN.md) · Experimental macOS CLI for renewing an existing iOS or iPadOS app over Wi-Fi.

## Why I built ReSignKit

I wanted AltStore to renew an app on my iPad automatically so I wouldn't have to re-sign it by hand every few days. I got stuck at the Apple ID sign-in step while installing AltStore through AltServer.

> AltServer could not sign in with your Apple ID. Your account information was entered incorrectly. (-20970)

I tried [iLoader 2.4.8](https://github.com/nab138/iloader/releases/tag/v2.4.8) with the same Apple ID. This time I could sign in and install the IPA.

I still had to remember to renew the app. At the time, iLoader didn't offer the automatic renewal workflow I wanted. I tried handing the job back to AltStore, but signing in brought me right back to **-20970**.

So I built ReSignKit. I wanted to keep the signing setup that worked with iLoader and let my Mac check when the app was due to expire, then renew it in place on my iPad over Wi-Fi.

ReSignKit needs one successful sign-in. It saves the developer session in macOS Keychain and tries to reuse it for future renewals. If your first sign-in fails with -20970 and you have no valid session, ReSignKit can't sign you in.

## Is this for me?

- You use macOS, Finder Wi-Fi sync and [iLoader](https://github.com/nab138/iloader) with one Apple account and the default Mac Anisette server. You have already installed a trusted IPA with iLoader. Its existing private key, certificate, registered App ID and device pairing must still work.
- You want to renew **one existing app on one device** with its original IPA. The installed ID must be the original ID plus a dot and your team ID. The signer reuses the main profile for extensions. Separate extension profiles, special apps, first installs and new certificate creation are unsupported.
- The Mac must be awake, logged in and able to reach the device and online services. Reserve the device's LAN address or supply a stable local hostname. Use only apps you have permission to sign. Back up the app's data before testing. An upgrade can interrupt a running app.

## Build and enroll

Use a private checkout, Xcode Command Line Tools, current stable Rust with edition 2024 and Python 3.12. Review the scripts and patch before running. No administrator privileges are needed.

```sh
bash build.sh
python3.12 -m venv .venv
source .venv/bin/activate
python -m pip install -r requirements.txt
python -m unittest -v
python -I renew.py enroll --ipa "/path/to/original.ipa" --host "device.local" --device "YOUR-FINDER-UDID"
python -I renew.py check
python -I renew.py login
python -I renew.py cached-check
python -I renew.py status
```

Replace the example values. In Finder, trust the device over USB, enable showing it on Wi-Fi and click its serial number to display its UDID. Keep the IPA outside the repository. Enrollment records the installed identity and IPA digest. It never installs an app. Only allow Keychain requests from a binary you built and trust. For a supported trusted-device challenge, enter the code in the local terminal. For unsupported challenges, complete authentication in iLoader first.

A successful `cached-check` prints `cache_hit` and `matched`. This mode cannot use the password fallback. `status` reads local metadata only. A reported lifetime is an upper bound. Apple can invalidate a session early.

## Schedule and recovery

```sh
python -I renew.py run
python -I renew.py enable
```

**Both commands can lead to installation.** The first checks now. The second installs a per-user LaunchAgent that checks every 15 minutes. Keep this checkout, virtual environment and IPA in place. Outside the last 72 hours of the recorded profile, checks skip network access. When due, the tool rechecks the device, signs, verifies the profile, certificate and main entitlements, upgrades and reads back the result. It rejects changed IPA contents and installations.

Device discovery failures before signing can be retried on the next check. A signing or installation failure leaves a review marker. Inspect the device and local log before restarting. For -20970 or a 2FA prompt, stop repeated attempts and check sign-in through iLoader. After resolving the issue, try `login`, then `cached-check`. Use `resume` only if the installation still matches. For changed state, disable scheduling and re-enroll after verifying the actual app and profile. Re-enrollment replaces the tracked target.

```sh
python -I renew.py disable
python -I renew.py clear
```

This removes the job and clears this account/team's local session. It does not revoke anything on Apple's servers. To uninstall, then remove the checkout and the ReSignKit support directory. See [security notes](SECURITY.md) before sharing diagnostics.

## Verification and licensing

The prototype demonstrated cross-process token reuse on one setup. This public adaptation has build, simulated renewal, read-only device and signed-bundle checks. A full unattended renewal with this public version remains unverified. No guarantee of compatibility with other accounts, apps or future API changes.

MIT. The build fetches [isideload 1.0.2](https://github.com/nab138/isideload), verifies its archive digest and applies [a restricted signing patch](existing-only.patch). The patch reuses existing provisioning state, keys and registered IDs. See [upstream license](LICENSE.isideload). Other dependencies retain their own licenses. No Apple software, apps or signing identities are distributed.
