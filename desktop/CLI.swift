import CryptoKit
import Darwin
import Foundation

private let usage = """
  ReSignKit 0.4.4 · macOS
  resignkit [--json] COMMAND
    status | apps | logs                 本地状态、应用、最近活动
    devices | certificates | probe       搜索设备、查询证书配额、测试 Apple 连接
    login | logout                       交互登录、清除会话（保留密钥）
    inspect FILE.ipa                     仅检查文件，不会替换 GUI 待安装项
    install FILE.ipa --device ID --yes   申请所需签名资源并安装或升级
    check [APP]                          在线回查，省略时检查当前团队全部应用
    memory APP --memory-limit on|off [--virtual-address on|off]
    两项均可单独指定，也适用于 install。保存后下次签名生效。
    renew APP | renew --all              立即续签；批量跳过已暂停的项目
    renew --due                           仅续签 72 小时内到期且未暂停的项目
    pause APP | resume APP               暂停或恢复单个项目
  APP 可用 apps 里的短 ID 或唯一包名。ID 由 devices 列出。
  --json 输出供脚本使用。后台自动检查仍需菜单栏运行，可由外部调度器调用 renew --due。
  """
func identifier(_ key: String) -> String {
  SHA256.hash(data: Data(key.utf8)).prefix(6).map { String(format: "%02x", $0) }.joined()
}
func terminalInput(_ prompt: String) -> String {
  guard isatty(STDIN_FILENO) == 1 else { return "" }
  var buffer = [CChar](repeating: 0, count: 1024)
  defer { buffer.withUnsafeMutableBytes { _ = memset_s($0.baseAddress!, $0.count, 0, $0.count) } }
  guard readpassphrase(prompt, &buffer, buffer.count, RPP_REQUIRE_TTY) != nil else { return "" }
  return String(cString: buffer)
}
struct Failure: Error {
  let message: String
  let code: Int32
  init(_ message: String, _ code: Int32 = 2) {
    self.message = message
    self.code = code
  }
}
@main struct CLI {
  static func main() {
    signal(SIGPIPE, SIG_IGN)
    var args = Array(CommandLine.arguments.dropFirst())
    let json = args.contains("--json")
    args.removeAll { $0 == "--json" }
    func output(_ data: Any, _ text: String, _ error: Bool = false) {
      if json,
        let bytes = try? JSONSerialization.data(
          withJSONObject: data, options: [.sortedKeys, .withoutEscapingSlashes])
      {
        print(String(decoding: bytes, as: UTF8.self))
      } else {
        let handle = error ? FileHandle.standardError : FileHandle.standardOutput
        let clean = text.unicodeScalars.filter {
          $0.value == 10 || !CharacterSet.controlCharacters.contains($0)
        }
        handle.write(Data((String(String.UnicodeScalarView(clean)) + "\n").utf8))
      }
    }
    if args.isEmpty || args == ["--help"] || args == ["help"] {
      output(["help": usage], usage)
      return
    }
    if args == ["--version"] {
      output(["version": "0.4.4"], "0.4.4")
      return
    }
    let command = args.removeFirst()
    let store = Store(cli: true)
    func require(_ condition: Bool, _ message: String = "参数不正确，请运行 resignkit --help。") throws {
      if !condition { throw Failure(message) }
    }
    func run(_ mode: String, _ req: Row = [:], _ url: URL? = nil, password: String = "") throws {
      store.perform(mode, req, url, password: password, origin: command == "renew" && args == ["--due"] ? "CLI 到期" : "CLI")
      while store.busy { RunLoop.main.run(until: Date().addingTimeInterval(0.04)) }
      if store.failed || store.blocked {
        throw Failure(store.status, store.lastStage == "too_soon" ? 4 : 1)
      }
    }
    func describe(_ r: Row) -> Row {
      var result: Row = [
        "id": identifier(r.key), "device": identifier(r.s("device")), "source": r.s("source"),
        "version": r.s("version"), "name": r.s("name"),
        "expires": ISO8601DateFormatter().string(from: r.expiry),
        "paused": r["paused"] as? Bool ?? false, "currentTeam": r.s("team") == store.team,
      ]
      for right in MemoryRight.allCases {
        result[right.rawValue] = right.desired(r)
        result[right.rawValue + "Active"] = right.active(r)
      }
      if let retry = renewAfter(r), retry > Date() {
        result["retryAfter"] = ISO8601DateFormatter().string(from: retry)
      }
      return result
    }
    do {
      if store.blocked { throw Failure(store.status, 3) }
      let rows = store.rows.filter { $0.s("team") == store.team }
      var memory = [String: Bool]()
      if command == "install" || command == "memory" {
        for right in MemoryRight.allCases {
          if let i = args.firstIndex(of: right.flag) {
            try require(i + 1 < args.count && ["on","off"].contains(args[i+1]))
            memory[right.rawValue] = args[i+1] == "on"
            args.removeSubrange(i...i+1)
          }
        }
      }
      switch command {
      case "status", "apps":
        try require(args.isEmpty)
        let apps = store.rows.map(describe)
        var lines = apps.map { r in
          [
            r.s("id"), r.s("source"), r.s("version"), r.s("device"), r.s("expires"),
            r["paused"] as? Bool == true ? "已暂停" : "未暂停",
            MemoryRight.allCases.map { right in
              let enabled = right.desired(r)
              return right.title + (enabled ? "开" : "关") + (enabled == (r[right.rawValue+"Active"] as? Bool) ? "" : "（待生效）")
            }.joined(separator: " · "),
            r["currentTeam"] as? Bool == true ? "" : "其他团队",
          ].joined(separator: "  ")
        }
        if command == "status" {
          lines.insert(
            "本地会话记录 " + (store.team.isEmpty ? "无" : "有") + " · 自动续签设置 " + (store.auto ? "开启" : "关闭")
              + " · 已知设备 " + String(store.known.count), at: 0)
        }
        output(
          [
            "apps": apps, "auto": store.auto, "hasAccount": !store.team.isEmpty,
            "knownDevices": store.known.count,
          ] as Row, lines.isEmpty ? "暂无应用" : lines.joined(separator: "\n"))
        return
      case "logs":
        try require(args.isEmpty)
        output(["logs": store.history], store.history.joined(separator: "\n"))
        return
      case "login":
        try require(args.isEmpty && isatty(STDIN_FILENO) == 1, "请在终端交互登录，不要把凭据放入命令行。")
        let email = terminalInput("Apple ID (hidden): ")
        try require(!email.isEmpty)
        let pw = terminalInput("Password: ")
        try require(!pw.isEmpty)
        store.verificationCode = { terminalInput("Apple 2FA code: ") }
        try run("login", ["email": email], password: pw)
      case "logout", "probe":
        try require(args.isEmpty)
        try run(command == "logout" ? "clear" : "probe")
      case "devices":
        try require(args.isEmpty)
        try run("devices")
        let devices = store.devices.map { ["id": identifier($0.s("id")), "link": $0.s("link")] }
        output(
          ["devices": devices],
          devices.map { ($0["id"] ?? "") + "  " + ($0["link"] ?? "") }.joined(separator: "\n"))
        return
      case "certificates":
        try require(args.isEmpty && !store.team.isEmpty, "请先登录。")
        try run(command, ["team": store.team])
        let certs = store.certificates.map {
          ["origin": $0.s("origin"), "expires": ISO8601DateFormatter().string(from: $0.expiry)]
        }
        output(
          ["certificates": certs, "quota": store.quota] as Row,
          ([store.quota] + certs.map { ($0["origin"] ?? "") + "  " + ($0["expires"] ?? "") })
            .joined(separator: "\n"))
        return
      case "inspect", "install":
        let install = command == "install"
        try require(
          install
            ? (args.count == 4 && args[1] == "--device" && args[3] == "--yes") : args.count == 1)
        let url = URL(fileURLWithPath: args[0]).resolvingSymlinksInPath()
        try require(
          url.pathExtension.lowercased() == "ipa"
            && (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true,
          "请选择可读取的 IPA 文件。")
        if install {
          try require(!store.team.isEmpty && store.pending == nil, "请先登录，且先处理 GUI 中待安装的 IPA。")
          try run("devices")
          let matches = store.devices.filter { identifier($0.s("id")) == args[2] }
          try require(matches.count == 1, "未找到唯一的目标设备。")
          store.selected = matches[0].s("id")
          store.host = matches[0].s("host")
        }
        store.previewOnly = !install
        try run("inspect", [:], url)
        guard let row = store.inspected else { throw Failure("无法读取 IPA 元数据。", 1) }
        if !install {
          output(
            row,
            row.s("source") + " " + row.s("version") + " · 扩展 "
              + String(row["extensions"] as? Int ?? 0))
          return
        }
        if !memory.isEmpty { store.setMemory(nil, memory) }
        store.install()
        while store.busy { RunLoop.main.run(until: Date().addingTimeInterval(0.04)) }
        if store.failed || store.blocked {
          let message = store.status
          if !store.blocked { store.discard() }
          throw Failure(message, 1)
        }
      case "memory", "pause", "resume", "renew", "check":
        try require(!store.team.isEmpty, "请先登录。")
        let all =
          (command == "check" && args.isEmpty)
          || (command == "renew" && (args == ["--all"] || args == ["--due"]))
        try require(all || (args.count == 1 && !args[0].hasPrefix("-")))
        let targets = rows.filter { r in
          if !all { return args[0] == identifier(r.key) || args[0] == r.s("source") }
          return command == "check"
            || (r["paused"] as? Bool != true
              && (args != ["--due"] || (r.retryReady && r.expiry.timeIntervalSinceNow <= 259200)))
        }
        try require(all || targets.count == 1, "找不到唯一应用，请使用 apps 列出的当前团队短 ID。")
        if command == "memory" {
          try require(!memory.isEmpty)
          store.setMemory(targets[0], memory)
        } else if command == "pause" || command == "resume" {
          store.pause(targets[0], command == "pause")
          if store.blocked { throw Failure(store.status, 1) }
          store.message(command == "pause" ? "已暂停。" : "已恢复。")
          store.log(activityName(targets[0]) + " · " + store.status)
        } else {
          var results = [Row]()
          var code: Int32 = 0
          for row in targets {
            do { try run(command, row) } catch let failure as Failure { code = failure.code }
            results.append([
              "id": identifier(row.key), "ok": !store.failed, "message": store.status,
              "stage": store.lastStage,
            ])
            if code != 0 { break }
          }
          output(
            ["ok": code == 0, "matched": targets.count, "results": results] as Row,
            results.isEmpty
              ? "没有符合条件的应用。"
              : results.map { $0.s("id") + "  " + $0.s("message") }.joined(separator: "\n"),
            code != 0)
          exit(code)
        }
      default: throw Failure("未知命令，请运行 resignkit --help。")
      }
      if store.blocked { throw Failure(store.status, 1) }
      output(["ok": true, "message": store.status] as Row, store.status)
    } catch let e as Failure {
      output(["ok": false, "message": e.message, "stage": store.lastStage] as Row, e.message, true)
      exit(e.code)
    } catch {
      output(["ok": false], "操作失败。", true)
      exit(1)
    }
  }
}
