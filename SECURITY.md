# Security and privacy

Use a private, trusted checkout. The scheduled task executes code from that directory. Never run it from a writable shared folder. Review changes before rebuilding. Only sign trusted IPAs. Archive checks are a precaution, not a sandbox.

- The helper reads the selected iLoader account, its saved password when login is necessary, existing signing key and provisioning state. It stores the developer token and account identifier in the login Keychain under `org.resignkit.xcode.v1`, scoped by team and account. Rebuilding can trigger new Keychain prompts.
- Apple and the default third-party Anisette service (`mac-ani.jkcoxson.com`) are involved in authentication. Use this tool only if you trust these services and the dependencies. The project does not operate an authentication server.
- The private state directory is `~/Library/Application Support/ReSignKit`. It contains device and team identifiers, profile metadata, app path and entitlements, IPA path and digest, and possibly logs. Temporary signed files can contain identifying data. The agent plist under `~/Library/LaunchAgents` contains local paths. Never post these files.
- Clear the cache before changing accounts. If the old iLoader account is no longer available, remove its ReSignKit item in Keychain Access. Local deletion is not server-side revocation.
- Report issues with the command name, stage, error code and software versions only. Never attach credentials, verification codes, account emails, full logs, device identifiers, pairing records, IPAs, profiles, certificates or screenshots containing personal details. Use private reporting for sensitive findings if available.

请勿上传原始日志、账号、验证码、令牌、配对记录、设备标识、证书、描述文件、IPA 或含个人信息的截图。反馈时只需提供命令名称、失败阶段、错误码与版本。请勿在其他人可写的共享目录中运行定时任务。

## Desktop preview / 桌面版

The preceding iLoader and LaunchAgent details apply to the CLI. The GUI uses a separate helper with private pipes and an independent Keychain service, `org.resignkit.desktop.v1`. Clearing its session removes the local ticket only. Anisette and per-account private keys remain. Removing those separately in Keychain Access can prevent reuse of a certificate. Sign-in uses a third-party Anisette provider. Passwords and codes are transient process data. No raw engine errors are retained in the activity list.

`~/Library/Application Support/ReSignKit Desktop` holds IPA copies, team and device references, optional LAN host, permissions, profile identifiers, fingerprints and recent status history. Temporary files may survive a crash. Keep this directory private. Review the team and destination before consenting to developer resource changes. Back up device data first. Disable automatic renewal and login launch before removing the application. Deleting local state does not undo remote registrations or installations.

桌面版不读取 iLoader。会话清除仅删除本地票据，私钥与 Anisette 保留。请勿公开资料库、原始日志或钥匙串内容。卸载前关闭自动续签及登录启动，清除会话。删除私钥会影响已有证书复用，删除资料库不会撤销开发者资源或卸载设备应用。
