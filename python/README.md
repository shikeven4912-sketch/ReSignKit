# ReSignKit Py 0.4.9 正式版

[下载 macOS 正式版 / Download for Apple Silicon](https://github.com/shikeven4912-sketch/ReSignKit/releases/tag/v0.4.9-py1-afc.1)

适用于 Apple Silicon 和 macOS 14 以上版本。解压后将 ReSignKit Py.app 放入应用程序目录。本版本采用本地临时签名，未经 Apple 公证。请核对发布页的 SHA-256，或从源码构建。

用 Swift 提供图形界面和 CLI，Rust 引擎负责签名，Python 与 pymobiledevice3 负责设备通信。支持自动续签和带密码的 PKCS#12 证书导入、导出。请妥善保管含私钥的 .p12 文件，切勿上传到公开仓库。首次连接请先配对并信任设备。避免用多个续签工具同时管理同一个应用。

上传中断时，当前源码会尝试恢复传输，详见下方的 AFC 上传恢复。若上传已完成，却长时间停在“正在安装”，可查看[小火箭与苹果在线授权排查](Shadowrocket.md)。本次正式版包含 AFC 修复，CLI 内部版本号仍为 0.4.9-py1。

## Build locally

On Apple Silicon, install Xcode Command Line Tools, stable Rust with Cargo, Python 3 and uv. From this directory in a clean checkout run:

```sh
bash package.sh
```

The script downloads dependencies, runs synthetic PKCS#12 tests and creates ReSignKit-Py-local.zip. Local builds may contain build paths. Keep credentials, private keys and device pairing records outside the checkout.

## AFC 上传恢复

“搜索设备”先查询 macOS 的 usbmuxd，再使用已保存地址和 Bonjour 查找已知设备。上传阶段优先使用 usbmuxd 按设备标识连接。系统暂未发现设备时，先建立已配对的直接连接，等待 3 秒后再查一次系统列表。只有未能切回系统连接或系统通道反复停滞时，才使用地址直连启动 AFC。两种方式都核对目标设备。

传输总预算仍为 330 秒。连续无进展时依次等待 2、5、10、20、30 秒，之后每次等待 30 秒。写入取得进展后重新从 2 秒开始。恢复时仅考虑设备文件大小和客户端确认偏移量中的较小者，校验前缀后续传。若摘要不匹配或设备不支持范围摘要，则从头写入。最终仍需通过完整大小和内容校验。未改变签名、安装提交、回执等待或全局调度。

在本目录使用装有 requirements.txt 依赖的 Python 3.12 执行离线测试，或使用应用内置的解释器：

```sh
"/Applications/ReSignKit Py.app/Contents/Resources/python/bin/python3.12" -B test_transport.py
```
