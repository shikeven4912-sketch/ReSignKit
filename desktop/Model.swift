import ServiceManagement
import SwiftUI
import UniformTypeIdentifiers
import UserNotifications

typealias Row = [String: Any]
extension Dictionary where Key == String, Value == Any {
  func s(_ k: String) -> String { self[k] as? String ?? "" }
  var retryReady: Bool { (self["retryAt"] as? Double ?? 0) <= Date().timeIntervalSince1970 }
  var expiry: Date { Date(timeIntervalSince1970: self["expires"] as? Double ?? 0) }
  var key: String { s("source") + "|" + s("device") + "|" + s("team") }
}
enum MemoryRight: String, CaseIterable {
  case memoryLimit, virtualAddress
  var title: String { self == .memoryLimit ? "增大内存限制" : "扩展虚拟地址空间" }
  var flag: String { self == .memoryLimit ? "--memory-limit" : "--virtual-address" }
  var entitlement: String {
    "com.apple.developer.kernel." + (self == .memoryLimit ? "increased-memory-limit" : "extended-virtual-addressing")
  }
  func active(_ row: Row) -> Bool { (row["ent"] as? Row)?[entitlement] as? Bool ?? false }
  func desired(_ row: Row) -> Bool { row[rawValue] as? Bool ?? active(row) }
}
let stages = [
  "pack": "正在压缩更新包…", "afc_connect": "正在连接设备文件服务…",
  "afc_ready": "正在检查设备可用空间…", "afc_open": "正在创建更新文件…",
  "afc_retry": "正在重新连接文件服务，尚未提交安装…",
  "afc_close": "正在完成文件传输…", "afc_size": "正在核对更新包大小…",
  "precheck": "正在复核原应用…", "proxy_connect": "正在连接安装服务…",
  "discovery": "正在查找已配对设备及可用地址…", "pairing": "正在验证配对和设备身份…",
  "heartbeat": "正在建立无线心跳…", "transfer": "正在传输更新包…",
  "read_device": "正在读取设备安装记录", "read_profile": "核对设备上的描述文件",
  "reconcile": "正在确认设备安装结果，请稍候…",
  "certificates": "查询开发证书和 App ID 配额",
  "apple_lookup": "连接 Apple 登录服务…",
  "devices": "搜索配对设备", "archive": "检查 IPA 结构和摘要", "session": "验证开发者会话", "anisette": "准备 Anisette",
  "login": "登录 Apple 账户", "code": "等待双重认证", "device": "连接设备", "before": "核对已安装应用",
  "register": "登记开发设备", "sign": "准备证书、App ID 和描述文件并签名", "verify": "检查签名、扩展和权限",
  "write": "正在安装，请保持连接", "after": "正在确认设备安装结果，请稍候…",
]
let errors = [
  "local_read": "无法读取本地更新包。",
  "pack": "无法创建或读取本地更新包，请检查 Mac 可用空间。",
  "afc_connect": "未能连接设备文件服务。", "afc_ready": "无法读取设备存储信息。",
  "afc_open": "设备未能创建更新文件。", "afc_space": "设备可用空间不足以存放更新包。",
  "afc_socket": "文件服务连接中断。", "afc_denied": "设备拒绝文件访问，请解锁后检查。",
  "afc_service": "设备文件服务未能完成请求。", "afc_timeout": "设备文件服务响应超时。",
  "afc_close": "未能确认文件写入完成。", "afc_size": "未能核实设备上的更新包大小。",
  "precheck": "更新包已传输，无法复核原应用。", "proxy_connect": "更新包已传输，无法连接安装服务。",
  "discovery": "暂未找到设备。请检查同一局域网和无线连接。",
  "pairing": "未能建立受信任的设备会话。请检查连接，必要时解锁并确认信任。",
  "wrong_device": "地址对应的设备身份不符，已停止操作。",
  "heartbeat": "未能维持无线心跳，请检查网络或解锁设备。",
  "profile_absent": "已读取设备描述文件列表，但未找到原描述文件。请检查安装状态。",
  "transfer": "更新包传输未完成。",
  "memory_limit": "签名未满足增大内存限制设置，请检查描述文件权限。未写入设备。",
  "virtual_address": "签名未满足扩展虚拟地址空间设置，请检查描述文件权限。未写入设备。",

  "expiry_short": "新描述文件的有效期须比当前到期时间和现在都晚 5 分钟以上。本次未达要求，未写入设备。",
  "certificate_changed": "签名证书与上次不同，已停止安装。",
  "extension_changed": "扩展数量、权限或签名证书发生变化，已停止安装。",
  "permissions_changed": "主应用权限已变化，已停止安装。",
  "installation_changed": "签名期间设备上的安装记录发生变化，请先回查。",
  "device_not_covered": "描述文件不包含所选设备，已停止安装。",
  "certificate_missing": "描述文件未授权当前签名证书，已停止安装。",
  "profile mismatch": "描述文件与证书、设备或应用身份不匹配，未写入设备。",
  "read_device": "未能读取安装记录。请检查设备连接、解锁状态及局域网权限。", "read_profile": "未能确认原描述文件，请检查设备连接并点按回查。",
  "reconcile": "未能确认安装结果，已暂停。请在设备上检查，避免重复安装。",
  "certificates": "查询证书失败，请稍后重试。",
  "apple_lookup": "无法连接 Apple 登录服务 gsa.apple.com，尚未提交密码。请检查网络、VPN 或代理。",
  "devices": "请解锁设备，用数据线连接并在 Finder 中确认信任。", "archive": "请检查 IPA 是否完整、包含单个主应用且未被替换。",
  "session": "会话不可用或无法连接 Apple，请检查网络并重新登录。", "anisette": "无法准备 Anisette，请检查网络和第三方服务。",
  "login": "登录未完成，请检查账户、网络及 Apple 的验证提示。", "code": "验证码未通过或已取消，请重新登录。",
  "device": "设备离线或未配对，请检查 Finder、局域网地址与信任状态。", "before": "未能核实原安装，可能已被更换或移除。请先检查设备。",
  "register": "设备注册失败，请检查团队权限和设备限额。", "sign": "签名失败，请检查开发证书、App ID 限额及应用能力。",
  "verify": "无法验证新应用包的代码签名或读取其签名信息，未写入设备。", "write": "安装未确认，请检查开发者模式、设备空间和应用限额。",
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
func activityTime(_ date: Date = Date()) -> String {
  let fmt = DateFormatter()
  fmt.locale = Locale(identifier: "en_US_POSIX")
  fmt.dateFormat = "yyyy-MM-dd HH:mm:ss"
  return fmt.string(from: date)
}
func activityName(_ row: Row) -> String {
  let name = row.s("name")
  guard !name.contains("@"), !name.contains("/"), !name.contains("\\") else { return "应用" }
  let clean = name.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) && !CharacterSet.newlines.contains($0) }
  return String(String(String.UnicodeScalarView(clean)).prefix(48)).trimmingCharacters(in: .whitespaces)
}
let receiptNotes = ["receipt_timeout":"等待安装回执超时", "receipt_missing":"未收到完整安装回执",
  "receipt_error":"安装服务返回错误", "reconcile":"已转入设备回查", "after":"已收到安装回执",
  "write":"开始安装请求", "afc_retry":"重新连接文件服务"]
func uploadLabel(_ stage: String) -> String? {
  guard stage.hasPrefix("upload_"), let n = Int(stage.dropFirst(7)), (1...9).contains(n/10), n % 10 == 0 else { return nil }
  return "已传输 " + String(n) + "%"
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
  var previewOnly = false
  var inspected: Row?
  let cli: Bool
  var locked = false
  var snapshot: Data?
  var refresh: Timer?
  @Published var lastStage = ""
  var verificationCode: () -> String = promptCode
  init(cli: Bool = false) {
    self.cli = cli
    umask(0o077)
    do {
      try fm.createDirectory(at: home, withIntermediateDirectories: true)
      lock = open(home.appendingPathComponent("lock").path, O_CREAT | O_RDWR | O_CLOEXEC, 0o600)
      guard lock >= 0 else { throw CocoaError(.fileLocking) }
      if acquire() {
        defer { if !cli { release() } }
        try reload()
        for url in try fm.contentsOfDirectory(at: home, includingPropertiesForKeys: nil)
        where url.lastPathComponent.hasPrefix("work-") { try? fm.removeItem(at: url) }
      } else if cli {
        blocked = true
        return
      }
    } catch {
      blocked = true
      message("资料库无法读取，请检查文件与目录权限。", true)
    }
    if cli { return }
    timer = Timer.scheduledTimer(withTimeInterval: 900, repeats: true) { [weak self] _ in
      self?.tick(automatic: true)
    }
    refresh = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
      guard let self, !self.busy, !self.blocked, self.acquire(quiet: true) else { return }
      defer { self.release() }
      do { try self.reload() } catch {
        self.blocked = true
        self.message("资料库读取失败。", true)
      }
    }
  }
  deinit { if lock >= 0 { close(lock) } }
  func acquire(quiet: Bool = false) -> Bool {
    if locked { return true }
    guard lock >= 0, flock(lock, LOCK_EX | LOCK_NB) == 0 else {
      if !quiet { message("资料库忙，另一项操作正在运行，请稍后重试。", true) }
      return false
    }
    locked = true
    return true
  }
  func release() {
    if locked {
      flock(lock, LOCK_UN)
      locked = false
    }
  }
  func reload() throws {
    let data = fm.fileExists(atPath: db.path) ? try Data(contentsOf: db) : nil
    guard data != snapshot else { return }
    guard let data, let state = try JSONSerialization.jsonObject(with: data) as? Row,
      let apps = state["apps"] as? [Row]
    else { throw CocoaError(.fileReadCorruptFile) }
    if team != state.s("team") {
      certificates = []
      quota = ""
    }
    rows = apps
    known = state["known"] as? [String] ?? []
    pending = state["pending"] as? Row
    team = state.s("team")
    auto = state["auto"] as? Bool ?? false
    history = state["history"] as? [String] ?? []
    snapshot = data
  }
  // Hold the lock through the engine's final readback. Reject stale UI actions.
  func begin() -> Bool {
    guard !blocked, acquire() else { return false }
    let previous = snapshot
    do { try reload() } catch {
      blocked = true
      message("资料库读取失败。", true)
      release()
      return false
    }
    if snapshot != previous {
      message("资料库已更新，请核对后重试。", true)
      release()
      return false
    }
    return true
  }
  func edit(_ operation: () -> Void) {
    let nested = locked
    guard begin() else { return }
    defer { if !nested { release() } }
    operation()
  }
  func clearHistory() {
    edit {
      history = []
      save()
    }
  }
  func save() {
    precondition(locked)

    guard !blocked else { return }
    do {
      let data = try JSONSerialization.data(
        withJSONObject: [
          "apps": rows, "team": team, "auto": auto, "history": history, "pending": pending as Any,
          "known": known,
        ] as Row
      )
      try data.write(to: db, options: .atomic)
      snapshot = data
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
  private var operation = ""
  private var trace: [String] = []
  private var appPrefix = ""
  private var percent = ""
  private func resetActivity() {
    operation = ""; trace = []; appPrefix = ""; percent = ""
  }
  private func progress(_ stage: String) {
    let upload = uploadLabel(stage)
    if let upload { percent = upload }
    if let label = stages[stage] ?? upload { message(appPrefix + label) }
    let track = stage.hasPrefix("afc_") || ["pack","transfer","precheck","proxy_connect"].contains(stage)
    if let note = receiptNotes[stage] ?? (track ? (stages[stage] ?? errors[stage]) : nil) {
      trace.append(String(activityTime().suffix(8)) + " " + note)
    }
  }
  func log(_ text: String) {
    let title = operation.isEmpty ? (cli ? "CLI" : "手动") + " #" + String(UUID().uuidString.prefix(8)) : operation
    let details = trace.isEmpty ? "" : "\n" + trace.joined(separator: " · ")
    history.insert(activityTime() + "  " + title + "  " + text + details, at: 0)
    history = Array(history.prefix(60))
    save()
  }
  func notify(_ body: String) {
    if cli { return }
    let c = UNMutableNotificationContent()
    c.title = "ReSignKit"
    c.body = body
    UNUserNotificationCenter.current().add(
      UNNotificationRequest(identifier: UUID().uuidString, content: c, trigger: nil))
  }
  func setAuto(_ value: Bool) {
    guard begin() else { return }
    defer { if !cli { release() } }
    auto = value
    save()
    if value && !cli {
      UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { ok, _ in
        if !ok { DispatchQueue.main.async { self.message("通知未授权，可在系统设置中开启。", true) } }
      }
    }
  }
  func addresses(_ id: String) -> [String] {
    guard !id.isEmpty else { return [] }
    let list = devices.filter { $0.s("id") == id } + rows.filter { $0.s("device") == id }
    return list.flatMap { [$0.s("host"), $0.s("lastAddress")] }.filter { !$0.isEmpty }
  }
  func tick(automatic: Bool = false) {
    guard auto, !busy, !blocked, !team.isEmpty else { return }
    guard begin() else { return }
    defer { if !busy && !cli { release() } }
    for i in rows.indices
    where rows[i].s("team") == team && rows[i].expiry.timeIntervalSinceNow <= 259200 {
      if rows[i]["warned"] == nil {
        rows[i]["warned"] = true
        notify("有应用即将到期或已过期，请查看续签状态。")
        save()
      }
      if rows[i]["paused"] as? Bool != true && rows[i].retryReady {
        perform("renew", rows[i], origin: automatic ? "自动" : "手动检查")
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
  func setMemory(_ row: Row?, _ values: [String: Bool]) {
    edit {
      if let row {
        guard let i = rows.firstIndex(where: { $0.key == row.key }) else { return }
        for (key, value) in values { rows[i][key] = value }
      } else {
        guard pending != nil else { return }
        for (key, value) in values { pending?[key] = value }
      }
      save()
      if !blocked { message("已保存内存设置，下次签名时生效。") }
    }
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
    edit {
      if let i = rows.firstIndex(where: { $0.key == row.key }) {
        rows[i]["paused"] = value
        save()
      }
    }
  }
  func remove(_ row: Row) {
    edit {
      rows.removeAll { $0.key == row.key }
      save()
      if !blocked && !rows.contains(where: { $0.s("file") == row.s("file") }),
        UUID(uuidString: row.s("file")) != nil
      {
        try? fm.removeItem(at: home.appendingPathComponent(row.s("file")))
      }
    }
  }
  func perform(_ mode: String, _ req: Row = [:], _ source: URL? = nil, password: String = "", origin: String? = nil) {
    guard !busy, !blocked else { return }
    lastStage = ""
    guard begin() else { return }
    resetActivity()
    let name = activityName(req)
    appPrefix = name.isEmpty ? "" : name + " · "
    let action = ["renew":"续签","install":"安装","check":"回查","inspect":"检查 IPA"][mode] ?? ""
    operation = (origin ?? (cli ? "CLI" : "手动")) + action + " #" + String(UUID().uuidString.prefix(8))
    if mode == "renew", let date = renewAfter(req), date > Date() {
      lastStage = "too_soon"
      message(
        appPrefix + "距上次签名不足 5 分钟。请在 " + retryTime(date) + " 后重试。现有签名仍有效，未更改暂停状态。",
        true)
      log(status)
      resetActivity()
      if !cli { release() }
      return
    }
    busy = true
    message(appPrefix + "正在准备…")
    if mode == "renew" || mode == "install" {
      pause(req, true)
      if blocked {
        busy = false
        if !cli { release() }
        return
      }
    }
    var payload = req
    if mode == "devices" {
      let ids = Set(known + rows.map { $0.s("device") })
      payload = ["known": Array(ids), "addresses": Dictionary(uniqueKeysWithValues: ids.map { ($0, addresses($0)) })]
    } else if ["check", "renew", "install"].contains(mode) {
      payload["hints"] = addresses(req.s("device"))
    }
    let request = payload
    let p = Process()
    child = p
    let work = home.appendingPathComponent("work-" + UUID().uuidString)
    let input = Pipe()
    let output = Pipe()
    p.standardInput = input
    p.standardOutput = output
    p.standardError = FileHandle.nullDevice
    let directory = Bundle.main.executableURL?.resolvingSymlinksInPath().deletingLastPathComponent()
    p.executableURL =
      (cli ? directory?.deletingLastPathComponent().appendingPathComponent("MacOS") : directory)?
      .appendingPathComponent("rkengine")
    p.currentDirectoryURL = work
    p.environment = ["TMPDIR": work.path, "HOME": NSHomeDirectory(), "PATH": "/usr/bin:/bin"]
    let watchdog = DispatchWorkItem { if p.isRunning { p.terminate() } }
    DispatchQueue.main.asyncAfter(deadline: .now() + 960, execute: watchdog)
    DispatchQueue.global(qos: .userInitiated).async {
      var stage = "local"
      var submitted = false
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
              if stage == "write" { submitted = true }
              let event = stage
              DispatchQueue.main.async { self.progress(event) }
              if stage == "code" {
                let code = DispatchQueue.main.sync { self.verificationCode() }
                try writer.write(contentsOf: Data((code + "\n").utf8))
              }
            } else if line.hasPrefix("RESULT ") {
              response = try JSONSerialization.jsonObject(with: Data(line.dropFirst(7).utf8))
            }
          }
        }
        p.waitUntilExit()
        if p.terminationStatus != 0 { response = nil }
        if mode == "inspect", !self.previewOnly, var row = response as? Row {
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
      let last = submitted && response == nil ? "reconcile" : stage
      DispatchQueue.main.async { self.finish(mode, req, result, last) }
    }
  }
  func discard() {
    edit {
      if let id = pending?.s("file"), UUID(uuidString: id) != nil {
        try? fm.removeItem(at: home.appendingPathComponent(id))
      }
      pending = nil
      save()
    }
  }
  func finish(_ mode: String, _ req: Row, _ result: Any?, _ stage: String) {
    defer { resetActivity(); if !cli { release() } }
    lastStage = stage
    busy = false
    child = nil
    guard let result else {
      var msg = errors[stage] ?? "操作中断，请检查文件权限、可用空间和应用完整性。"
      let channel = stage.hasPrefix("afc_") || stage == "transfer" || uploadLabel(stage) != nil
      if channel {
        msg = (errors[stage] ?? "更新包传输中断。") + (percent.isEmpty ? "" : "上次进度 " + percent + "。")
      }
      if channel || ["precheck","proxy_connect","pack","local_read"].contains(stage) {
        msg += "未提交安装，原应用未受影响。"
      }
      msg = appPrefix + msg
      let transient = (channel || ["discovery","pairing","heartbeat","read_device","read_profile","precheck","proxy_connect"].contains(stage)) && mode == "renew"
      if transient, let i = rows.firstIndex(where: { $0.key == req.key }) {
        rows[i]["paused"] = req["paused"] as? Bool == true
        let count = min(4, (req["retryCount"] as? Int ?? 0) + 1)
        let minutes = [15,30,60,120][count-1]
        rows[i]["retryCount"] = count
        rows[i]["retryAt"] = Date().addingTimeInterval(Double(minutes*60)).timeIntervalSince1970
        if req["paused"] as? Bool != true {
          msg += auto ? (req.expiry.timeIntervalSinceNow > 259200 ? " 已保留自动续签，到期前 72 小时内再检查。" : " 已保留自动续签，最早 " + String(minutes) + " 分钟后重试。") : " 未暂停，下次到期检查将按重试间隔处理。"
        }
      }
      message(msg, true)
      if stage == "expiry_short" && mode == "renew" { pause(req, req["paused"] as? Bool == true) }
      log(msg)
      if !transient && stage != "expiry_short" && ["renew", "install"].contains(mode) {
        notify("操作失败，自动重试已暂停。" + msg)
      }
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
      inspected = data
      if previewOnly {
        message("检查通过")
        return
      }
      discard()
      pending = data
      message(activityName(data) + " · 已检查 IPA，请核对安装信息。")
    case "check":
      if let i = rows.firstIndex(where: { $0.key == req.key }), !data.s("host").isEmpty {
        rows[i]["lastAddress"] = data.s("host")
      }
      message(appPrefix + "设备中的应用、权限和描述文件与记录一致。")
    default:
      var row = req.merging(data) { _, new in new }
      row["signedAt"] = data["signedAt"] ?? Date().timeIntervalSince1970
      row["paused"] = false
      row["warned"] = nil
      row["retryAt"] = nil
      row["retryCount"] = nil
      let old = rows.first { $0.key == row.key }
      rows.removeAll { $0.key == row.key }
      rows.append(row)
      if mode == "install" { pending = nil }
      save()
      if blocked { return }
      if let old, old.s("file") != row.s("file") { removeUnused(old.s("file")) }
      message(appPrefix + (mode == "renew" ? "续签成功，已验证新签名。" : "安装完成，已验证新签名。"))
    }
    log(status)
  }
  func removeUnused(_ id: String) {
    if UUID(uuidString: id) != nil && !rows.contains(where: { $0.s("file") == id }) {
      try? fm.removeItem(at: home.appendingPathComponent(id))
    }
  }
}

// Older records have no signing timestamp. Only infer the seven-day window
// for a profile that still has almost exactly seven days remaining.
func renewAfter(_ row: Row) -> Date? {
  if let t = row["signedAt"] as? Double, row.expiry > Date(), t <= Date().timeIntervalSince1970 {
    return Date(timeIntervalSince1970: floor(t) + 301)
  }
  let remaining = row.expiry.timeIntervalSinceNow
  guard remaining > 604499 && remaining <= 604800 else { return nil }
  return row.expiry.addingTimeInterval(-604800 + 301)
}

func retryTime(_ date: Date) -> String {
  let f = DateFormatter()
  f.locale = Locale(identifier: "en_US_POSIX")
  f.dateFormat = Calendar.current.isDateInToday(date) ? "HH:mm:ss" : "MM-dd HH:mm:ss"
  return f.string(from: date)
}
