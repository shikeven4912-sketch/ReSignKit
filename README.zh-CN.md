# ReSignKit

[English](README.md) · macOS 无线自动续签命令行工具，实验版。

## 为什么写这个工具

最初用 AltServer 安装 AltStore 时遇到了 Apple ID 登录错误 **-20970**，弹窗原文如下。

> AltServer could not sign in with your Apple ID. Your account information was entered incorrectly. (-20970)

大意是 AltServer 无法使用你的 Apple ID 登录，提示账户信息输入有误。仅凭这条提示无法判断具体原因。

ReSignKit 解决的是续签时反复登录的问题。首次成功认证后，它把开发者会话存入 Mac 钥匙串。后续进程会先检查会话和开发者团队，尽量避免重复提交密码。**首次登录仍需成功。** 如果第一次就遇到 -20970 且没有有效会话，本工具无法保证解决。它独立运行，不修改 AltServer 或 AltStore，也不能跳过双重认证或延长苹果的描述文件期限。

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
