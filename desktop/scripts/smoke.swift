import SwiftUI

@main struct Smoke {
  static func main() throws {
    let base = URL(fileURLWithPath: CommandLine.arguments[1])
    precondition(home.path.hasPrefix(base.path + "/"))
    let m = Store()
    precondition(!m.blocked && !m.auto && m.team.isEmpty)
    let ipa = base.appendingPathComponent("sample.ipa")
    func drain() {
      let stop = Date().addingTimeInterval(15)
      while m.busy && stop > Date() { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
      precondition(!m.busy)
    }
    m.importIPA(ipa)
    drain()
    precondition(m.pending?.s("source") == "org.example.test", m.status)
    let id = m.pending!.s("file")
    m.discard()
    precondition(!fm.fileExists(atPath: home.appendingPathComponent(id).path))
    try Data().write(to: ipa)
    m.importIPA(ipa)
    drain()
    precondition(m.failed && m.pending == nil)
    m.team = "TEST"
    m.rows = [["team": "TEST", "expires": Date().timeIntervalSince1970 + 300000]]
    m.auto = true
    m.tick()
    precondition(!m.busy)
    m.rows[0]["expires"] = 0
    m.rows[0]["warned"] = true
    m.pause(m.rows[0], true)
    m.tick()
    precondition(!m.busy && m.rows[0].expiry.timeIntervalSinceNow < 0)
    m.rows[0]["retryAt"] = Date().addingTimeInterval(900).timeIntervalSince1970
    m.pause(m.rows[0], false)
    m.tick()
    precondition(!m.busy && !m.rows[0].retryReady)
    print("PASS backoff, import, cleanup, rejection, outside window, pause")
  }
}
