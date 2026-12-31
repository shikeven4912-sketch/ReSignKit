# ReSignKit Py 0.4.9-py1

[下载 macOS 预发布版 / Download for Apple Silicon](https://github.com/shikeven4912-sketch/ReSignKit/releases/tag/v0.4.9-py1)

适用于 Apple Silicon 和 macOS 14 以上版本。解压后将 ReSignKit Py.app 放入应用程序目录。本版本采用本地临时签名，未经 Apple 公证。请核对发布页的 SHA-256，或从源码构建。

用 Swift 提供图形界面和 CLI，Rust 引擎负责签名，Python 与 pymobiledevice3 负责设备通信。支持自动续签和带密码的 PKCS#12 证书导入、导出。请妥善保管含私钥的 .p12 文件，切勿上传到公开仓库。首次连接请先配对并信任设备。避免用多个续签工具同时管理同一个应用。

## Build locally

On Apple Silicon, install Xcode Command Line Tools, stable Rust with Cargo, Python 3 and uv. From this directory in a clean checkout run:

```sh
bash package.sh
```

The script downloads dependencies, runs synthetic PKCS#12 tests and creates ReSignKit-Py-local.zip. Local builds may contain build paths. Keep credentials, private keys and device pairing records outside the checkout.
