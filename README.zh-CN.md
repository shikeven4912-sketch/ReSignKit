# ReSignKit

**只需在 Mac 上安装 ReSignKit。** 与 AltStore Classic 不同，iPhone 或 iPad 上无需再侧载管理客户端，ReSignKit 本身不会占用设备的侧载应用名额。自动续签由 Mac 发起，请保持 Mac 登录、唤醒、程序运行，并确保已配对的设备可通过局域网或 USB 连接。

[下载 ReSignKit Py 0.4.9 正式版 · Apple 芯片 · macOS 14 及以上](https://github.com/shikeven4912-sketch/ReSignKit/releases/download/v0.4.9-py1-afc.1/ReSignKit-Py-0.4.9-py1-afc.1.zip)

## 桌面测试版

[独立 Mac 应用与使用说明](desktop/README.zh-CN.md) · 下文仅适用于原命令行版本。

[ReSignKit Py 无线传输与断点续传](python/README.md) · [小火箭开启后安装很慢怎么办？](python/Shadowrocket.md)

## CLI

[English](README.md) · macOS 无线自动续签命令行工具，实验版。

## 为什么写 ReSignKit

我最初只是想让 AltStore 自动给 iPad 上的应用续签，省得每隔几天就得手动重签一次。没想到，用 AltServer 安装 AltStore 时，登录 Apple ID 这一步就卡住了。

> AltServer could not sign in with your Apple ID. Your account information was entered incorrectly. (-20970)

后来我换成了 [iLoader 2.4.8](https://github.com/nab138/iloader/releases/tag/v2.4.8)。用同一个 Apple ID，这次顺利登录了，IPA 也装上了。

应用是装好了，可续签还得自己记着。iLoader 当时没法按我想要的方式自动续签，我又试着让 AltStore 接手，结果登录时还是遇到了 **-20970**。

于是我写了 ReSignKit。我想保留 iLoader 已经能用的签名方式，让 Mac 定期检查应用的签名还剩多久，快到期时就通过 Wi-Fi 给 iPad 上的应用原地续签。

ReSignKit 需要先成功登录一次，之后会把开发者会话保存在 Mac 钥匙串里，续签时优先复用。如果首次登录就遇到 -20970，且没有可用的会话，这个工具也无法替你完成登录。

## 适用条件

- Mac 已经用 Finder 与 iPhone 或 iPad 配对，并开启通过 Wi-Fi 显示设备。设备有稳定的局域网地址或主机名。
- 已通过 [iLoader](https://github.com/nab138/iloader) 安装目标应用，仅配置一个账号，使用默认 Mac Anisette 服务。已有的钥匙串凭据、证书、私钥、App ID 和配对记录仍有效。
- 当前版本管理一台设备上的一个应用。需要保留当时使用的原始 IPA。已安装的包名应为原始包名加英文句点和团队 ID。扩展需与主程序共用描述文件。暂不支持单独签名的扩展、特殊应用、新建证书或首次安装。
- 仅使用来源可信且有权签名的应用。先备份数据。自动原地更新可能中断正在运行的应用。

## 安装和首次验证

准备 Xcode 命令行工具、支持 2024 edition 的稳定版 Rust 和 Python 3.12。在仅自己可写的项目目录内检查脚本及补丁，然后运行以下命令。无需管理员权限。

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

请将路径、设备主机名和 UDID 换成自己的值。在 Finder 中点按设备序列号可查看 UDID。IPA 放在仓库之外。登记过程只核对安装状态并保存 IPA 摘要。只给自己编译并信任的程序授权钥匙串。需要受信任设备验证码时在本机终端输入，遇到不支持的认证方式请先在 iLoader 中处理。

`cached-check` 禁止回退到密码登录。出现 `cache_hit` 和 `matched` 表示会话复用成功且证书匹配。`status` 只看本地记录。苹果可能提前撤销会话。

## 启用自动续签

```sh
python -I renew.py run
python -I renew.py enable
```

第一条立即检查，第二条注册每 15 分钟检查一次的用户级 LaunchAgent。**进入到期前 72 小时后，两者都可能触发原地安装。** 在此之前只读取本地到期时间。请保持 Mac 登录、唤醒且能访问设备和在线服务，并保留项目、虚拟环境和原 IPA 的路径。

到期窗口内，程序核对设备和应用，在线签名，校验描述文件、证书和主程序权限，最后原地更新并回查。设备暂时离线时会等下次检查。进入签名阶段后若失败则暂停，避免重复认证。日志位于 `~/Library/Application Support/ReSignKit/schedule.log`。

若遇到 -20970 或双重认证要求，请先停止重复尝试，在 iLoader 中核实登录。解决后运行 `login` 和 `cached-check`。只有设备安装状态未变且已确认安全时才运行 `python -I renew.py resume`。如果实际安装发生变化，请先停用定时任务，人工核实后重新登记。重新登记会替换原有目标。

## 停用和清理

```sh
python -I renew.py disable
python -I renew.py clear
```

这两条命令分别移除定时任务、删除当前账号和团队在本工具中的本地会话。苹果服务器上的令牌不会被撤销。卸载时再删除本项目和上述 ReSignKit 支持目录。提交问题前请阅读[安全说明](SECURITY.md)。

原型已在一套环境中验证跨进程复用。公开版完成了编译、模拟流程、设备只读核对和已有签名包检查，尚未完整验证无人值守的真实续签。不同账号、应用和后续接口变化都可能影响结果。

本项目使用 MIT 许可证。构建脚本下载并校验 isideload 1.0.2，再应用只复用已有签名资源的补丁。保留[上游许可证](LICENSE.isideload)。其他依赖遵循各自许可证。
