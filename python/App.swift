import ServiceManagement
import SwiftUI
import UniformTypeIdentifiers

final class Lifecycle: NSObject, NSApplicationDelegate {
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
    sender.setActivationPolicy(.regular)
    return true
  }
  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}
// Observe only the main window. Closing file pickers and sheets must not hide the Dock icon.
private struct MainWindowPolicy: NSViewRepresentable {
  final class Observer: NSView {
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      let center = NotificationCenter.default
      center.removeObserver(self, name: NSWindow.willCloseNotification, object: nil)
      center.removeObserver(self, name: NSWindow.didBecomeKeyNotification, object: nil)
      guard let window else { return }
      center.addObserver(self, selector: #selector(closing), name: NSWindow.willCloseNotification, object: window)
      center.addObserver(self, selector: #selector(showing), name: NSWindow.didBecomeKeyNotification, object: window)
    }
    @objc private func closing() {
      NSApp.setActivationPolicy(.accessory)
    }
    @objc private func showing() {
      if NSApp.activationPolicy() != .regular { NSApp.setActivationPolicy(.regular) }
    }
  }
  func makeNSView(context: Context) -> Observer { Observer() }
  func updateNSView(_ view: Observer, context: Context) {}
}
@main struct ReSignKit: App {
  static let menuIcon: NSImage = {
    let icon = NSImage(named: "MenuTemplate") ?? NSApp.applicationIconImage!
    icon.size = NSSize(width: 18, height: 18)
    icon.isTemplate = true
    return icon
  }()
  @NSApplicationDelegateAdaptor(Lifecycle.self) var lifecycle
  @StateObject var m = Store()
  var body: some Scene {
    Window("ReSignKit Py", id: "main") {
      Root(m: m).frame(minWidth: 820, minHeight: 610).background(MainWindowPolicy())
    }
      .defaultSize(width: 960, height: 710)
      .commands {
        CommandGroup(replacing: .newItem) {
          Button("导入 IPA…") { m.choose() }.keyboardShortcut("o").disabled(m.busy || m.blocked)
        }
      }
    MenuBarExtra { Tray(m: m) } label: {
      Image(nsImage: Self.menuIcon).accessibilityLabel("ReSignKit Py")
    }
  }
}
struct Tray: View {
  @ObservedObject var m: Store
  @Environment(\.openWindow) var open
  var body: some View {
    Button("显示 ReSignKit Py") {
      NSApp.setActivationPolicy(.regular)
      open(id: "main")
      NSApp.activate(ignoringOtherApps: true)
    }
    Text(m.status)
    Divider()
    Button(m.auto ? "暂停自动续签" : "开启自动续签") { m.setAuto(!m.auto) }.disabled(m.busy || m.team.isEmpty)
    Button("检查到期应用") { m.tick() }.disabled(!m.auto || m.busy)
    Divider()
    Button("退出 ReSignKit Py") { NSApp.terminate(nil) }.disabled(m.busy)
  }
}
struct Root: View {
  @ObservedObject var m: Store
  @State var email = ""
  @State var password = ""
  @State var confirm = false
  @State var dropping = false
  @State var loginItem = SMAppService.mainApp.status == .enabled
  let titles = ["我的应用", "账户与设备", "自动续签", "活动记录"]
  let icons = [
    "square.grid.2x2", "person.crop.circle", "clock.arrow.circlepath", "list.bullet.rectangle",
  ]
  var body: some View {
    NavigationSplitView {
      VStack(alignment: .leading, spacing: 20) {
        HStack(spacing: 10) {
          Image(nsImage: NSApp.applicationIconImage)
            .resizable().scaledToFit().frame(width: 48, height: 48)
            .frame(width: 40, height: 40)
          Text("ReSignKit Py").font(.title3.bold())
        }.padding(.horizontal, 14).padding(.top, 16)
        List(selection: $m.page) {
          ForEach(0..<4) { i in Label(titles[i], systemImage: icons[i]).tag(i).padding(.vertical, 5)
          }
        }.listStyle(.sidebar)
        VStack(alignment: .leading, spacing: 9) {
          Label(m.team.isEmpty ? "未登录" : "团队 " + m.team, systemImage: "person.circle")
          HStack {
            Circle().fill(m.auto ? Color.green : .secondary).frame(width: 7, height: 7)
            Text(m.auto ? "自动续签已开启" : "自动续签已暂停")
          }.font(.caption).foregroundStyle(.secondary)
        }.padding(18)
      }.navigationSplitViewColumnWidth(min: 172, ideal: 194, max: 234)
    } detail: {
      VStack(spacing: 0) {
        ScrollView {
          VStack(alignment: .leading, spacing: 19) {
            HStack {
              Text(titles[m.page]).font(.largeTitle.bold())
              Spacer()
              if m.page == 0 {
                Button {
                  m.choose()
                } label: {
                  Label("导入 IPA", systemImage: "plus")
                }.buttonStyle(.borderedProminent).controlSize(.large)
              }
            }
            switch m.page {
            case 0: library
            case 1: account
            case 2: settings
            default: logs
            }
          }.padding(26).frame(maxWidth: 850, alignment: .leading).disabled(m.busy || m.blocked)
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
        Divider()
        HStack(spacing: 10) {
          if m.busy {
            ProgressView().controlSize(.small)
          } else {
            Image(systemName: m.failed ? "exclamationmark.triangle.fill" : "info.circle")
              .foregroundStyle(m.failed ? Color.orange : .secondary)
          }
          Text(m.status).fontWeight(.regular).textSelection(.enabled).lineLimit(1).help(m.status).frame(maxWidth: .infinity,alignment:.leading)
          Spacer()
          if m.page != 1 && m.failed && !m.blocked && !["too_soon", "expiry_short"].contains(m.lastStage) {
            Button("账户与设备") { m.page = 1 }
          }
        }.padding(.horizontal, 20).padding(.vertical, 13)
      }.background(Color(nsColor: .windowBackgroundColor))
    }
    .onChange(of: m.page) { _, p in if p != 1 { password = "" } }
    .onDrop(of: [UTType.fileURL], isTargeted: $dropping) { items in
      guard !m.busy, !m.blocked, let item = items.first else { return false }
      item.loadDataRepresentation(forTypeIdentifier: UTType.fileURL.identifier) { data, _ in
        if let data, let u = URL(dataRepresentation: data, relativeTo: nil), u.isFileURL {
          DispatchQueue.main.async { m.importIPA(u) }
        }
      }
      return true
    }
    .alert("确认签名并安装？", isPresented: $confirm) {
      Button("取消", role: .cancel) {}
      Button("签名并安装") { m.install() }
    } message: {
      Text(
        "目标设备为 " + deviceName + "，团队为 " + m.team
          + "。将按需注册设备、App ID 和应用组，配置能力、下载描述文件，并在没有匹配证书时申请开发证书。不会撤销证书。同标识应用会原地升级，请先备份数据，并停用其他续签任务。")
    }
  }
  var deviceName: String { m.devices.first { $0.s("id") == m.selected }?.s("name") ?? "未选择" }
  func panel<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
    VStack(alignment: .leading, spacing: 14, content: content).padding(19).frame(
      maxWidth: .infinity, alignment: .leading
    ).background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 15))
      .overlay(RoundedRectangle(cornerRadius: 15).stroke(.quaternary))
  }
  @ViewBuilder var library: some View {
    if m.pending == nil {
      Button {
        m.choose()
      } label: {
        HStack(spacing: 22) {
          Image(systemName: "shippingbox.fill").font(.system(size: 46)).foregroundStyle(
            .blue.gradient
          ).frame(width: 76)
          VStack(alignment: .leading, spacing: 8) {
            Text("拖入 IPA 文件").font(.title2.bold())
            Text("或点按此处选择文件，先检查，再安装。").foregroundStyle(.secondary)
          }
          Spacer()
          Image(systemName: "arrow.up.right.circle").font(.title2).foregroundStyle(.blue)
        }.padding(26).frame(maxWidth: .infinity, minHeight: 137).background(
          LinearGradient(
            colors: [.blue.opacity(dropping ? 0.25 : 0.11), .cyan.opacity(0.045)],
            startPoint: .topLeading, endPoint: .bottomTrailing),
          in: RoundedRectangle(cornerRadius: 18)
        ).overlay(
          RoundedRectangle(cornerRadius: 18).stroke(
            .blue.opacity(0.35), style: StrokeStyle(lineWidth: 1.3, dash: [6, 5])))
      }.buttonStyle(.plain)
    } else if let r = m.pending {
      panel {
        HStack {
          Label("等待安装", systemImage: "shippingbox").foregroundStyle(.blue)
          Spacer()
          Button("取消导入") { m.discard() }
        }
        Text(r.s("name") + "  " + r.s("version")).font(.title2.bold())
        Text(r.s("source")).textSelection(.enabled)
        ForEach(MemoryRight.allCases, id: \.self) { right in
          Picker(right.title, selection: Binding(
            get: { (r[right.rawValue] as? Bool).map { $0 ? 1 : 0 } ?? -1 },
            set: { choice in
              m.edit {
                m.pending?[right.rawValue] = choice < 0 ? nil : (choice == 1)
                m.save()
              }
            })) {
              Text("沿用").tag(-1)
              Text("开启").tag(1)
              Text("关闭").tag(0)
            }.pickerStyle(.segmented).frame(maxWidth: 380)
        }
        Text("沿用已保存或已安装的权限。首次安装按签名配置处理，仅针对主应用。").font(.caption).foregroundStyle(.secondary)
        Text("包含 \(r["extensions"] as? Int ?? 0) 个扩展。扩展单独注册，安装前检查签名和权限。").foregroundStyle(
          .secondary)
        HStack {
          Text(deviceName)
          Spacer()
          Button("账户与设备") { m.page = 1 }
          Button("安装或升级…") { confirm = true }.buttonStyle(.borderedProminent).disabled(
            m.team.isEmpty || m.selected.isEmpty)
        }
      }
    }
    if m.rows.isEmpty {
      Text("首次使用").font(.title3.bold())
      panel {
        guide(1, "登录 Apple 账户", "使用受信任设备完成双重认证。", !m.team.isEmpty, 1)
        Divider()
        guide(2, "连接 iPhone 或 iPad", "在 Finder 中信任设备，开启通过 Wi-Fi 显示。", !m.selected.isEmpty, 1)
        Divider()
        guide(3, "安装并启用自动续签", "仅使用可信 IPA，在设备设置中开启开发者模式。", false, 2)
      }
    } else {
      HStack {
        Text("已安装 · \(m.rows.count)").font(.title3.bold())
        Spacer()
        Button("续签设置") { m.page = 2 }
      }
      ForEach(m.rows.indices, id: \.self) { i in appRow(m.rows[i]) }
    }
  }
  func guide(_ i: Int, _ title: String, _ sub: String, _ done: Bool, _ page: Int) -> some View {
    HStack(spacing: 14) {
      Text(done ? "✓" : String(i)).font(.headline).foregroundStyle(done ? Color.green : .blue)
        .frame(width: 30, height: 30).background(.blue.opacity(0.09), in: Circle())
      VStack(alignment: .leading, spacing: 5) {
        Text(title).font(.headline)
        Text(sub).font(.callout).foregroundStyle(.secondary)
      }
      Spacer()
      Button(i == 1 ? "账户" : i == 2 ? "设备" : "设置") { m.page = page }
    }
  }
  func appRow(_ r: Row) -> some View {
    let paused = r["paused"] as? Bool == true
    let left = r.expiry.timeIntervalSinceNow
    return panel {
      HStack {
        Text(r.s("name")).font(.title3.bold())
        Text(r.s("version")).foregroundStyle(.secondary)
        Spacer()
        Text(
          r.needsReview ? (r.verifying ? "等待设备确认" : "旧记录失同步") : left <= 0
            ? "已到期"
            : left < 86400
              ? "剩余 \(Int(ceil(left/3600))) 小时" : "剩余 \(Int(left/86400)) 天 \(Int(left/3600)%24) 小时"
        ).foregroundStyle(left < 259200 ? Color.orange : .green)
      }
      Text(r.s("model") + "  ·  " + r.s("source") + "." + r.s("team")).textSelection(.enabled)
      if r.needsReview {
        Label(r.verifying ? "已保留提交凭据。只回查设备，不会重复安装。" : "旧记录无法确认当前签名。可用本地 IPA 原地重装，保留续签设置。", systemImage: "clock.badge.questionmark")
          .foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
        if let t = r["retryAt"] as? Double, !paused && m.auto && r.verifying {
          Text("最早复核时间 " + Date(timeIntervalSince1970:t).formatted()).font(.caption)
        }
      } else if r.hold {
        Text("自动续签受阻，请查看活动记录后手动重试。").foregroundStyle(.orange)
      }
      Text((paused ? "手动暂停  ·  " : "") + (r["expires"] == nil ? "尚无已核验到期时间" : (r.needsReview ? "上次记录 " : "到期时间 ") + r.expiry.formatted())).foregroundStyle(.secondary)
      HStack(spacing: 16) {
        ForEach(MemoryRight.allCases, id: \.self) { right in
          Toggle(right.title, isOn: Binding(
            get: { right.desired(r) },
            set: { m.setMemory(r, [right.rawValue: $0]) }
          )).toggleStyle(.checkbox).disabled(r.s("team") != m.team || r.needsReview)
        }
      }
      if MemoryRight.allCases.contains(where: { $0.active(r) != $0.desired(r) }) {
        Text("内存设置待生效，将在下次手动或自动续签时应用。").font(.caption).foregroundStyle(.orange)
      }
      HStack {
        if r.needsReview {
          if r.verifying { Button("刷新状态") { m.perform("check", r) } }
          else { Button("原地重装") { m.replaceLegacy(r) }.buttonStyle(.borderedProminent) }
        } else {
          Button("立即续签") { m.perform("renew", r) }.buttonStyle(.borderedProminent)
          Button("回查") { m.perform("check", r) }
        }
        Button(paused ? "恢复" : "暂停") { m.pause(r, !paused) }
        Spacer()
        Menu("更多") {
          Button("停止管理并删除本地副本", role: .destructive) { m.remove(r) }
        }.fixedSize()
      }.disabled(r.s("team") != m.team)
    }
  }
  @ViewBuilder var account: some View {
    panel {
      Label("Apple 账户", systemImage: "person.crop.circle").font(.title3.bold())
      if !m.team.isEmpty {
        HStack {
          Text("已保存会话  ·  团队 " + m.team)
          Spacer()
          Button("清除会话") { m.perform("clear") }
        }
      }
      TextField("Apple ID", text: $email)
      SecureField("密码", text: $password)
      Text(
        "登录会连接 Apple 和第三方 Anisette 服务 mac-ani.jkcoxson.com。密码及验证码仅用于本次认证，会话与签名密钥存入独立钥匙串。多团队默认使用首个团队。"
      ).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
      HStack {
        Button(m.team.isEmpty ? "登录" : "重新认证") {
          m.perform("login", ["email": email], password: password)
          password = ""
        }.buttonStyle(.borderedProminent).disabled(email.isEmpty || password.isEmpty)
        Button("测试 Apple 连接") { m.perform("probe") }
        if m.probing { ProgressView().controlSize(.small) }
      }
      HStack(alignment: .top, spacing: 7) {
        Image(systemName: m.probing || m.probeResult.isEmpty ? "info.circle" : (m.probeFailed ? "exclamationmark.triangle.fill" : "checkmark.circle.fill"))
          .foregroundStyle(m.probeFailed ? Color.orange : (m.probing || m.probeResult.isEmpty ? Color.secondary : Color.green))
        Text(m.probeResult.isEmpty ? "测试连接不会提交账号或密码。" : m.probeResult)
          .textSelection(.enabled).font(.callout).fixedSize(horizontal: false, vertical: true)
      }.frame(maxWidth: .infinity, minHeight: 44, alignment: .topLeading)
      if !m.team.isEmpty {
        Divider()
        HStack {
          Button("查看开发证书与 App ID 列表") { m.perform("certificates", ["team": m.team]) }
          Button("导入 .p12…") { m.transferIdentity() }
        }
        Text("换 Mac 时，先查询证书，在 ReSignKit 证书旁导出加密文件。新 Mac 登录同一账户后导入。")
          .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
        if !m.quota.isEmpty {
          Text(m.quota).font(.headline)
          Text("撤销可释放开发证书名额，不会释放 App ID。下方仅列出本资料库直接签名的应用。").font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
          ForEach(m.certificates.indices, id: \.self) { i in
            let c = m.certificates[i]
            HStack {
              Text(c.s("origin") == "Other" ? c.s("kind") : c.s("origin"))
              let fp = c.s("fingerprint")
              if fp.count == 64 { Text("…" + fp.suffix(8)).font(.caption.monospaced()).foregroundStyle(.secondary).textSelection(.enabled) }
              Spacer()
              if let date = c["expires"] as? Double {
                Text(
                  Date(timeIntervalSince1970: date).formatted(date: .long, time: .omitted) + " 到期")
              }
              if c.s("origin") == "ReSignKit" && fp.count == 64 {
                Button("导出 .p12…") { m.transferIdentity(c) }.controlSize(.small)
              }
              Button("撤销证书…",role: .destructive) { m.revokeCertificate(c) }.controlSize(.small)
                .disabled(m.busy || fp.count != 64 || c["canRevoke"] as? Bool != true)
            }
            if !m.affected(c.s("fingerprint")).isEmpty {
              Text("本机关联 · " + m.affected(c.s("fingerprint")).joined(separator: "、")).font(.caption).foregroundStyle(.secondary)
            }
          }
          Divider()
          if let ids = m.appIDs {
            Text("已登记的 App ID · " + String(ids.count)).font(.headline)
            Text("免费个人团队的 App ID 有效期为 7 天。暂停续签不会立即释放名额。扩展随主应用续签。")
              .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            ForEach(ids.indices, id: \.self) { i in
              RegisteredID(m: m, item: ids[i])
              if i < ids.count - 1 { Divider() }
            }
          } else {
            Text("未能读取 App ID 列表，请重新查询。").foregroundStyle(.orange)
          }
        }
      }
    }.textFieldStyle(.roundedBorder).controlSize(.large)
    panel {
      HStack {
        Label("配对设备", systemImage: "iphone").font(.title3.bold())
        Spacer()
        Button("搜索设备") { m.perform("devices") }
      }
      if m.devices.isEmpty {
        Text("用 USB 连接并解锁设备，在 Finder 和设备上确认信任，再点按搜索设备。").foregroundStyle(.secondary)
      } else {
        Picker("安装到", selection: $m.selected) {
          ForEach(m.devices.indices, id: \.self) { i in
            let d = m.devices[i]
            Text(d.s("name") + " · " + d.s("link") + " · " + d.s("id").suffix(4)).tag(d.s("id"))
          }
        }.onChange(of: m.selected) { _, id in
          m.host = m.devices.first { $0.s("id") == id }?.s("host") ?? ""
        }
        TextField("可选备用地址，例如设备的局域网 IPv4", text: $m.host).textFieldStyle(.roundedBorder)
        Text("安装时记录备用地址，用于 Finder 无法自动发现设备时连接。").font(.caption).foregroundStyle(.secondary)
        Button("返回我的应用") { m.page = 0 }
      }
    }
  }
  @ViewBuilder var settings: some View {
    panel {
      Toggle("自动续签", isOn: Binding(get: { m.auto }, set: { m.setAuto($0) })).toggleStyle(.switch)
        .disabled(m.team.isEmpty)
      Text("启用后，每 15 分钟检查一次。进入到期前 72 小时后会通知并自动原地升级，可能中断正在使用的应用。失败后暂停该应用，请核实后手动恢复。").foregroundStyle(
        .secondary)
      Divider()
      Toggle(
        "登录 Mac 时启动",
        isOn: Binding(
          get: { loginItem },
          set: { v in
            do {
              if v {
                try SMAppService.mainApp.register()
              } else {
                try SMAppService.mainApp.unregister()
              }
              loginItem = SMAppService.mainApp.status == .enabled
              if v && !loginItem { SMAppService.openSystemSettingsLoginItems() }
            } catch { m.message("请将应用移入应用程序目录，并检查系统登录项权限。", true) }
          })
      ).toggleStyle(.switch)
      Text("关闭窗口后菜单栏仍会运行。请保持 Mac 登录、唤醒并与设备处于同一网络，退出软件会停止检查。").foregroundStyle(.secondary)
      Button("立即检查到期应用") { m.tick() }.disabled(!m.auto)
    }
    panel {
      Label("本地资料库", systemImage: "lock.shield").font(.headline)
      Text("原始 IPA 副本与设备记录保存在这台 Mac 上。停止管理不会卸载设备上的应用。")
      Button("在 Finder 中显示") { NSWorkspace.shared.open(home) }
    }
  }
  @ViewBuilder var logs: some View {
    if m.history.isEmpty {
      ContentUnavailableView(
        "暂无活动", systemImage: "clock", description: Text("这里显示应用、操作来源、时间和结果，不保存原始通信内容。"))
    } else {
      Button("清除记录") {
        m.clearHistory()
      }
      panel {
        ForEach(m.history.indices, id: \.self) { i in
          let entry = m.history[i].split(separator: "\n", maxSplits: 1)
          VStack(alignment: .leading, spacing: 5) {
            Text(String(entry.first ?? "")).textSelection(.enabled)
            if entry.count == 2 {
              DisclosureGroup("操作详情") {
                Text(String(entry[1]).replacingOccurrences(of: " · ", with: "\n"))
                  .font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                  .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
              }.font(.callout)
            }
          }.padding(.vertical, 4)
          Divider()
        }
      }
    }
  }
}

private struct RegisteredID: View {
  @ObservedObject var m: Store
  let item: Row
  var body: some View {
    let id = item.s("identifier")
    let main = m.rows.filter { $0.s("team") == m.team && $0.s("source") + "." + m.team == id }
    let parent = m.rows.first { $0.s("team") == m.team && ($0["extensionRights"] as? Row)?[m.team + "." + id] != nil }
    let name = main.first?.s("name") ?? item.s("name")
    VStack(alignment: .leading, spacing: 4) {
      HStack {
        Text(name).font(.body.weight(.medium))
        if let parent { Text(parent.s("name") + " 扩展").foregroundStyle(.secondary) }
        else if main.isEmpty { Text("未在此版本管理").foregroundStyle(.secondary) }
        Spacer()
        if let r = main.first, main.count == 1 {
          if r.pausedByUser { Text("已暂停续签").foregroundStyle(.secondary) }
          else { Button("暂停续签") { m.pause(r, true) }.controlSize(.small).disabled(m.busy) }
        }
      }
      Text(id).font(.system(.caption, design: .monospaced)).textSelection(.enabled).foregroundStyle(.secondary)
      if let t = item["expires"] as? Double {
        Text("登记到期 " + Date(timeIntervalSince1970: t).formatted(date: .abbreviated, time: .shortened)).font(.caption)
      } else { Text("Apple 未返回到期时间").font(.caption).foregroundStyle(.secondary) }
    }.padding(.vertical, 3)
  }
}
