import ServiceManagement
import SwiftUI
import UniformTypeIdentifiers
import UserNotifications

typealias Row = [String: Any]
extension Dictionary where Key == String, Value == Any {
  func s(_ k: String) -> String { self[k] as? String ?? "" }
  var expiry: Date { Date(timeIntervalSince1970: self["expires"] as? Double ?? 0) }
  var key: String { s("source") + "|" + s("device") + "|" + s("team") }
}
let stages = [
  "read_device": "正在读取设备安装记录", "read_profile": "核对设备上的描述文件",
  "reconcile": "安装回执中断，正在核对设备上的实际状态…",
  "certificates": "查询开发证书和 App ID 配额",
  "apple_lookup": "连接 Apple 登录服务…",
  "devices": "搜索配对设备", "archive": "检查 IPA 结构和摘要", "session": "验证开发者会话", "anisette": "准备 Anisette",
  "login": "登录 Apple 账户", "code": "等待双重认证", "device": "连接设备", "before": "核对已安装应用",
  "register": "登记开发设备", "sign": "准备证书、App ID 和描述文件并签名", "verify": "检查签名、扩展和权限",
  "write": "正在安装，请保持连接", "after": "回查设备和描述文件",
]
let errors = [
  "read_device": "未能读取安装记录。请检查设备连接、解锁状态及局域网权限。", "read_profile": "未能确认原描述文件，请检查设备连接并点按回查。",
  "reconcile": "未能确认安装结果，已暂停。请在设备上检查，避免重复安装。",
  "certificates": "查询证书失败，请稍后重试。",
  "apple_lookup": "无法连接 Apple 登录服务 gsa.apple.com，尚未提交密码。请检查网络、VPN 或代理。",
  "devices": "请解锁设备，用数据线连接并在 Finder 中确认信任。", "archive": "请检查 IPA 是否完整、包含单个主应用且未被替换。",
  "session": "会话不可用或无法连接 Apple，请检查网络并重新登录。", "anisette": "无法准备 Anisette，请检查网络和第三方服务。",
  "login": "登录未完成，请检查账户、网络及 Apple 的验证提示。", "code": "验证码未通过或已取消，请重新登录。",
  "device": "设备离线或未配对，请检查 Finder、局域网地址与信任状态。", "before": "未能核实原安装，可能已被更换或移除。请先检查设备。",
  "register": "设备注册失败，请检查团队权限和设备限额。", "sign": "签名失败，请检查开发证书、App ID 限额及应用能力。",
  "verify": "签名、有效期、扩展或权限检查未通过，已停止安装。", "write": "安装未确认，请检查开发者模式、设备空间和应用限额。",
  "after": "已发送安装请求，回查失败。请在设备上人工核实。", "-20970": "Apple 拒绝登录（-20970），请暂停重试，检查账户状态。",
  "-22410": "Apple 认证失败（-22410），请稍后重试。", "7460": "开发证书已达上限，未撤销任何证书。",
  "identity required": "未找到匹配的开发证书。请重新导入并确认申请。", "special app": "不支持需要注入证书或配对记录的应用。",
]
let fm = FileManager.default
let home = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
  .appendingPathComponent("ReSignKit Desktop")
let db = home.appendingPathComponent("library.json")
func promptCode() -> String {
  NSApp.activate(ignoringOtherApps: true)
  let a = NSAlert()
  a.messageText = "Apple 双重认证"
  a.informativeText = "请输入受信任设备上显示的六位验证码。"
  let field = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 260, height: 26))
  a.accessoryView = field
  a.addButton(withTitle: "验证")
  a.addButton(withTitle: "取消")
  a.window.initialFirstResponder = field
  field.placeholderString = "6 位数字"
  while a.runModal() == .alertFirstButtonReturn {
    let code = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
    if code.utf8.count == 6 && code.utf8.allSatisfy({ (48...57).contains($0) }) { return code }
    a.informativeText = "验证码应为六位数字，请重新输入。"
    field.stringValue = ""
  }
  return ""
}
final class Store: ObservableObject {
  @Published var rows: [Row] = []
  @Published var certificates: [Row] = []
  @Published var quota = ""
  var known: [String] = []
  @Published var devices: [Row] = []
  @Published var selected = ""
  @Published var host = ""
  @Published var pending: Row?
  @Published var team = ""
  @Published var busy = false
  @Published var status = "准备就绪"
  @Published var failed = false
  @Published var auto = false
  @Published var history: [String] = []
  @Published var page = 0
  @Published var blocked = false
  var timer: Timer?
  var child: Process?
  var lock: Int32 = -1
  init() {
    umask(0o077)
    do {
      try fm.createDirectory(at: home, withIntermediateDirectories: true)
      lock = open(home.appendingPathComponent("lock").path, O_CREAT | O_RDWR, 0o600)
      guard lock >= 0, flock(lock, LOCK_EX | LOCK_NB) == 0 else { throw CocoaError(.fileLocking) }
      if fm.fileExists(atPath: db.path) {
        guard let state = try JSONSerialization.jsonObject(with: Data(contentsOf: db)) as? Row,
          let apps = state["apps"] as? [Row]
        else { throw CocoaError(.fileReadCorruptFile) }
        rows = apps
        known = state["known"] as? [String] ?? []
        pending = state["pending"] as? Row
        team = state.s("team")
        auto = state["auto"] as? Bool ?? false
        history = state["history"] as? [String] ?? []
      }
      for url in try fm.contentsOfDirectory(at: home, includingPropertiesForKeys: nil)
      where url.lastPathComponent.hasPrefix("work-") { try? fm.removeItem(at: url) }
    } catch {
      blocked = true
      message("资料库已被占用或无法读取，请关闭其他实例并检查目录权限。", true)
    }
    timer = Timer.scheduledTimer(withTimeInterval: 900, repeats: true) { [weak self] _ in
      self?.tick()
    }
  }
  func save() {
    guard !blocked else { return }
    do {
      try JSONSerialization.data(
        withJSONObject: [
          "apps": rows, "team": team, "auto": auto, "history": history, "pending": pending as Any,
          "known": known,
        ] as Row
      ).write(to: db, options: .atomic)
    } catch {
      auto = false
      blocked = true
      message("无法保存资料库。已停止操作，请检查磁盘空间。", true)
    }
  }
  func message(_ text: String, _ bad: Bool = false) {
    failed = bad
    status = text
  }
  func log(_ text: String) {
    history.insert(Date().formatted(date: .abbreviated, time: .shortened) + "  " + text, at: 0)
    history = Array(history.prefix(60))
    save()
  }
  func notify(_ body: String) {
    let c = UNMutableNotificationContent()
    c.title = "ReSignKit"
    c.body = body
    UNUserNotificationCenter.current().add(
      UNNotificationRequest(identifier: UUID().uuidString, content: c, trigger: nil))
  }
  func setAuto(_ value: Bool) {
    auto = value
    save()
    if value {
      UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { ok, _ in
        if !ok { DispatchQueue.main.async { self.message("通知未授权，可在系统设置中开启。", true) } }
      }
    }
  }
  func tick() {
    guard auto, !busy, !blocked, !team.isEmpty else { return }
    for i in rows.indices
    where rows[i].s("team") == team && rows[i].expiry.timeIntervalSinceNow <= 259200 {
      if rows[i]["warned"] == nil {
        rows[i]["warned"] = true
        notify("有应用即将到期或已过期，请查看续签状态。")
        save()
      }
      if rows[i]["paused"] as? Bool != true {
        perform("renew", rows[i])
        return
      }
    }
  }
  func choose() {
    let p = NSOpenPanel()
    p.allowedContentTypes = [UTType(filenameExtension: "ipa") ?? .data]
    p.allowsMultipleSelection = false
    if p.runModal() == .OK, let url = p.url { importIPA(url) }
  }
  func importIPA(_ url: URL) {
    guard url.pathExtension.lowercased() == "ipa" else {
      message("请选择 .ipa 文件。", true)
      return
    }
    page = 0
    perform("inspect", [:], url)
  }
  func install() {
    guard var row = pending, !selected.isEmpty, !team.isEmpty else { return }
    row["team"] = team
    row["device"] = selected
    row["host"] = host.trimmingCharacters(in: .whitespacesAndNewlines)
    row["model"] = devices.first { $0.s("id") == selected }?.s("name") ?? "iOS"
    if let old = rows.first(where: { $0.key == row.key }) {
      row = old.merging(row) { _, new in new }
    }
    perform("install", row)
  }
  func pause(_ row: Row, _ value: Bool) {
    if let i = rows.firstIndex(where: { $0.key == row.key }) {
      rows[i]["paused"] = value
      save()
    }
  }
  func remove(_ row: Row) {
    rows.removeAll { $0.key == row.key }
    save()
    if !blocked && !rows.contains(where: { $0.s("file") == row.s("file") }),
      UUID(uuidString: row.s("file")) != nil
    {
      try? fm.removeItem(at: home.appendingPathComponent(row.s("file")))
    }
  }
  func perform(_ mode: String, _ req: Row = [:], _ source: URL? = nil, password: String = "") {
    guard !busy, !blocked else { return }
    busy = true
    message("正在准备…")
    if mode == "renew" || mode == "install" {
      pause(req, true)
      if blocked {
        busy = false
        return
      }
    }
    let request: Row =
      mode == "devices" ? ["known": Array(Set(known + rows.map { $0.s("device") }))] : req
    let p = Process()
    child = p
    let work = home.appendingPathComponent("work-" + UUID().uuidString)
    let input = Pipe()
    let output = Pipe()
    p.standardInput = input
    p.standardOutput = output
    p.standardError = FileHandle.nullDevice
    p.executableURL = Bundle.main.url(forAuxiliaryExecutable: "rkengine")
    p.currentDirectoryURL = work
    p.environment = ["TMPDIR": work.path, "HOME": NSHomeDirectory(), "PATH": "/usr/bin:/bin"]
    let watchdog = DispatchWorkItem { if p.isRunning { p.terminate() } }
    DispatchQueue.main.asyncAfter(deadline: .now() + 960, execute: watchdog)
    DispatchQueue.global(qos: .userInitiated).async {
      var stage = "local"
      var response: Any?
      defer {
        watchdog.cancel()
        try? fm.removeItem(at: work)
      }
      do {
        try fm.createDirectory(at: work, withIntermediateDirectories: false)
        let ipa = work.appendingPathComponent("Input.ipa")
        if let source {
          try fm.copyItem(at: source, to: ipa)
        } else if ["install", "renew"].contains(mode) {
          guard UUID(uuidString: req.s("file")) != nil else { throw CocoaError(.fileNoSuchFile) }
          try fm.copyItem(at: home.appendingPathComponent(req.s("file")), to: ipa)
        }
        p.arguments = [mode]
        try p.run()
        let writer = input.fileHandleForWriting
        if !["inspect", "clear", "probe"].contains(mode) {
          var data = try JSONSerialization.data(withJSONObject: request)
          data.append(10)
          if mode == "login" { data.append(Data((password + "\n").utf8)) }
          try writer.write(contentsOf: data)
        }
        var buffer = Data()
        while true {
          let chunk = output.fileHandleForReading.availableData
          if chunk.isEmpty { break }
          buffer.append(chunk)
          while let end = buffer.firstIndex(of: 10) {
            let line = String(decoding: buffer[..<end], as: UTF8.self)
            buffer.removeSubrange(...end)
            if line.hasPrefix("STAGE ") {
              stage = String(line.dropFirst(6))
              if let progress = stages[stage] {
                DispatchQueue.main.async { self.message(progress) }
              }
              if stage == "code" {
                let code = DispatchQueue.main.sync { promptCode() }
                try writer.write(contentsOf: Data((code + "\n").utf8))
              }
            } else if line.hasPrefix("RESULT ") {
              response = try JSONSerialization.jsonObject(with: Data(line.dropFirst(7).utf8))
            }
          }
        }
        p.waitUntilExit()
        if p.terminationStatus != 0 { response = nil }
        if mode == "inspect", var row = response as? Row {
          response = nil
          let id = UUID().uuidString
          try fm.moveItem(at: ipa, to: home.appendingPathComponent(id))
          row["file"] = id
          response = row
        }
      } catch {
        if p.isRunning { p.terminate() }
        response = nil
      }
      let result = response
      let last = stage
      DispatchQueue.main.async { self.finish(mode, req, result, last) }
    }
  }
  func discard() {
    if let id = pending?.s("file"), UUID(uuidString: id) != nil {
      try? fm.removeItem(at: home.appendingPathComponent(id))
    }
    pending = nil
    save()
  }
  func finish(_ mode: String, _ req: Row, _ result: Any?, _ stage: String) {
    busy = false
    child = nil
    guard let result else {
      let msg = errors[stage] ?? "操作中断，请检查文件权限、可用空间和应用完整性。"
      message(msg, true)
      log(msg)
      if ["renew", "install"].contains(mode) { notify("操作失败，自动重试已暂停。" + msg) }
      return
    }
    let data = result as? Row ?? [:]
    switch mode {
    case "probe": message("Apple 登录服务可达。测试未提交账号或密码。")
    case "certificates":
      certificates = data["certs"] as? [Row] ?? []
      quota = "iOS 开发证书 · " + String(certificates.count) + " 张"
      if let free = data["available"] as? Int, let max = data["max"] as? Int {
        quota += "   ·   App ID 可用 " + String(free) + " / " + String(max)
      }
      message("证书列表已更新，未修改开发者资源。")
    case "login":
      certificates = []
      quota = ""
      team = data.s("team")
      message("登录成功，开发者会话已保存。")
      page = 0
    case "clear":
      certificates = []
      quota = ""
      team = ""
      auto = false
      message("会话已清除，签名密钥已保留。")
    case "devices":
      devices = []
      for d in result as? [Row] ?? [] where !devices.contains(where: { $0.s("id") == d.s("id") }) {
        devices.append(d)
      }
      selected = devices.first?.s("id") ?? ""
      known = Array(Set(known + devices.map { $0.s("id") }))
      host = devices.first?.s("host") ?? ""
      message(
        devices.isEmpty ? "未发现配对设备，请解锁并连接 USB，在 Finder 中信任此 Mac。" : "设备连接已验证。", devices.isEmpty)
    case "inspect":
      discard()
      pending = data
      message("已检查 IPA，请核对安装信息。")
    case "check": message("设备中的应用、权限和描述文件与记录一致。")
    default:
      var row = req.merging(data) { _, new in new }
      row["paused"] = false
      row["warned"] = nil
      let old = rows.first { $0.key == row.key }
      rows.removeAll { $0.key == row.key }
      rows.append(row)
      if mode == "install" { pending = nil }
      save()
      if blocked { return }
      if let old, old.s("file") != row.s("file") { removeUnused(old.s("file")) }
      message("安装完成，已通过设备回查。")
    }
    log(status)
  }
  func removeUnused(_ id: String) {
    if UUID(uuidString: id) != nil && !rows.contains(where: { $0.s("file") == id }) {
      try? fm.removeItem(at: home.appendingPathComponent(id))
    }
  }
}
