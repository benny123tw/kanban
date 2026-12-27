import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

@MainActor @Observable private final class ScrollTarget {
  var row: SettingsRowID?
}

private struct ScrolledPane: View {
  let settings: SettingsModel
  let issues: IssueServersModel
  @Bindable var target: ScrollTarget

  var body: some View {
    IssuesSettingsView(settings: settings, issues: issues, onScreen: false).scrollsToSearchResult($target.row)
  }
}

extension PaletteWindowTests {
  private typealias Fixture = IssueServersFixture

  private static func settingsWindow(
    _ fixture: IssueServersFixture, keymap: Keymap
  ) -> (SwitchingWindow, SettingsModel) {
    let settings = SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: MemoryDefaults())
    settings.history.visit(.issues)
    let window = SwitchingWindow(
      contentRect: NSRect(origin: .zero, size: Theme.Metric.settingsDefault), styleMask: [.titled, .closable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentViewController = NSHostingController(
      rootView: SettingsView(settings: settings, issues: fixture.servers, setUpBusy: false) {}.environment(keymap))
    window.setContentSize(Theme.Metric.settingsDefault)
    return (window, settings)
  }

  private static func sheetWindow(_ sheet: IssueServerSheetModel, open: @escaping (URL) -> Void = { _ in }) -> NSWindow {
    let window = DismissibleWindow(
      contentRect: NSRect(x: 0, y: 0, width: ProjectSheet.width, height: 420), styleMask: [.titled], backing: .buffered,
      defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(
      rootView: IssueServerSheet(sheet).environment(
        \.openURL,
        OpenURLAction {
          open($0)
          return .handled
        }))
    return window
  }

  private static func press(_ keyCode: Int, _ characters: String, in window: NSWindow) async throws {
    try #require(window.performKeyEquivalent(with: try keyEvent(keyCode, characters, [])), "nothing took the key")
    await window.update()
  }

  private static func pressReturn(in window: NSWindow) async throws {
    let taken = window.performKeyEquivalent(with: try keyEvent(36, "\r", []))
    if !taken, let editor = window.firstResponder as? NSTextView { editor.insertNewline(nil) }
    await window.update()
  }

  private static func enter(_ texts: [String], in sheet: NSWindow) async throws {
    for text in texts {
      let editor = try #require(sheet.firstResponder as? NSTextView)
      editor.insertText(text, replacementRange: editor.selectedRange())
      await sheet.update()
      editor.insertNewline(nil)
      await sheet.update()
    }
  }

  /// The secure field shares no editor with the other field, so the class tells which one has the keyboard.
  private static func tokenHasTheKeyboard(in window: NSWindow) -> Bool {
    (window.firstResponder as? NSTextView)?.delegate is NSSecureTextField
  }

  private static func addressHasTheKeyboard(in window: NSWindow) -> Bool {
    window.firstResponder is NSTextView && !tokenHasTheKeyboard(in: window)
  }

  @Test func thePaneSaysHowEachServerIs() async throws {
    let f = try Fixture(linked: [.jira: 4])
    defer { f.directory.remove() }
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.isEnabled("Connect Jira…") == true })
      #expect(window.spoken.filter { $0.text == "Not connected" }.count == 3)
      #expect(window.speaks("Show issues from your Gitea server on their tasks"))
      #expect(!window.speaks("Linked tasks"))

      f.fake.add(.jira, Fixture.jira)
      f.fake.add(.gitea, Fixture.gitea)
      await f.servers.read()
      #expect(await eventually(in: window) { window.speaks("jira.acme.test") && window.speaks("git.acme.test:3000") })
      #expect(window.spoken.filter { $0.text == "Checking…" }.count == 2)
      #expect(!window.speaks("Linked tasks"), "the board was not read yet")
      await f.board.refresh()
      #expect(await eventually(in: window) { window.speaks("4") })
      #expect(window.spoken.filter { $0.text == "Linked tasks" }.count == 2)

      await f.servers.check()
      #expect(await eventually(in: window) { window.speaks("Connected · checked just now") })
      #expect(window.speaks("Connected without encryption · checked just now"))

      f.fake.checkErrors[.jira] = .Token(message: "Jira refused the token.")
      await f.servers.check()
      #expect(await eventually(in: window) { window.speaks("Jira refused the token.") })
      #expect(window.speaks("Checked just now"))
      #expect(!window.speaks("Connected · checked just now"))

      f.fake.readError = .Other(message: "The file comes from a newer version of Kanban.")
      await f.servers.read()
      #expect(await eventually(in: window) { window.speaks("The file comes from a newer version of Kanban.") })
      #expect(!window.speaks("Jira"))
    }
  }

  private static func pairs(in window: NSWindow) -> [(label: String, value: String)] {
    func pairs(below element: AnyObject, depth: Int = 0) -> [(label: String, value: String)] {
      guard depth < 100 else { return [] }
      let value: (() -> Any?)? = element.accessibilityValue
      let pair = (element.accessibilityLabel?()).flatMap { label in
        (value?() as? String).map { (label: label, value: $0) }
      }
      let children = (element.accessibilityChildren?() ?? []).flatMap {
        pairs(below: $0 as AnyObject, depth: depth + 1)
      }
      return [pair].compactMap(\.self) + children
    }
    return window.contentView.map { pairs(below: $0) } ?? []
  }

  private static func values(of label: String, in window: NSWindow) -> [String] {
    pairs(in: window).filter { $0.label == label }.map(\.value)
  }

  @Test func aRefusedCertificateIsShownAndTrustedWithTheConnection() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = f.filledSheet(.jira, Fixture.jira)
    let window = Self.sheetWindow(sheet)
    defer { window.close() }
    let refused = Fixture.refused()

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.isEnabled("Connect") == true })
      f.fake.connectError = .UntrustedCertificate(message: Fixture.untrusted, certificate: refused)
      try window.press("Connect")
      #expect(await eventually(in: window) { window.speaks(Fixture.untrusted) })
      #expect(await eventually(in: window) { window.isEnabled("Trust and Connect") == true })
      #expect(!window.speaks("Connect"))
      #expect(!window.spoken.contains { $0.text.contains("keychain") }, "the hint takes the place of the token’s")
      #expect(window.spoken.contains { $0.text.hasPrefix("Compare the SHA-256 with the one your browser shows") })
      for (label, value) in [
        ("Issued to", "jira.acme.test"), ("Issued by", "Acme Internal CA"), ("Valid", "1 Mar 2024 to 1 Mar 2029"),
        ("SHA-256", refused.certificate.fingerprint),
      ] {
        #expect(Self.values(of: label, in: window) == [value], "\(label)")
      }

      f.fake.connectError = nil
      #expect(window.firstResponder is NSTextView, "a field has the keyboard")
      try await Self.pressReturn(in: window)
      for _ in 0..<5 { await window.update() }
      #expect(f.fake.sentTokens.count == 1, "Return trusts no certificate")
      #expect(window.isEnabled("Trust and Connect") == true)
      try window.press("Trust and Connect")
      #expect(await eventually(in: window) { f.fake.server(.jira)?.trustedCertificate == refused.certificate })
      #expect(f.fake.sentTokens.map(\.trusted) == [nil, refused.certificate])
    }
  }

  @Test func thePaneShowsATrustedCertificateAndStopsTrustingItOnRequest() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let pinned = Fixture.certificate()
    f.fake.add(.jira, Fixture.jira, trusting: pinned)
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }

    try await withVoiceOver {
      await f.servers.check()
      let trusted = "Connected · certificate trusted in Kanban only · checked just now"
      #expect(await eventually(in: window) { window.speaks(trusted) })
      #expect(window.speaks("Trusted certificate"))
      #expect(window.speaks("Valid until 1 Mar 2029, SHA-256 \(pinned.fingerprint)"))
      #expect(window.isEnabled("Change Jira Token…") == true)
      for answer in ["Cancel", "Stop Trusting"] {
        try window.press("Stop Trusting Jira Certificate…")
        #expect(await eventually(in: window) { window.attachedSheet != nil })
        let alert = try #require(window.attachedSheet?.contentView)
        #expect(Self.texts(in: alert).contains("Stop trusting the certificate of jira.acme.test?"))
        try #require(Self.buttons(in: alert).first { $0.title == answer }, "no \(answer)").performClick(nil)
        #expect(await eventually(in: window) { window.attachedSheet == nil })
        if answer == "Cancel" { #expect(f.fake.server(.jira)?.trustedCertificate == pinned) }
      }
      #expect(await eventually(in: window) { window.speaks("Connected · checked just now") })
      #expect(!window.speaks("Trusted certificate"))
      #expect(f.fake.server(.jira)?.trustedCertificate == nil)
    }
  }

  @Test func aChangedCertificateIsReviewedBeforeItIsTrusted() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let old = f.fake.add(.jira, Fixture.jira, trusting: Fixture.certificate())
    let shown = Fixture.refused("b")
    f.fake.checkErrors[.jira] = .CertificateChanged(message: Fixture.changed, certificate: shown)
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }

    try await withVoiceOver {
      await f.servers.check()
      #expect(await eventually(in: window) { window.speaks("The certificate changed, so Kanban sent nothing") })
      #expect(!window.speaks("Trusted certificate"))
      #expect(!window.speaks("Change Jira Token…"))
      #expect(window.isEnabled("Disconnect Jira…") == true)

      for answer in ["Cancel", "Trust New Certificate"] {
        try window.press("Review Jira Certificate…")
        #expect(await eventually(in: window) { window.attachedSheet != nil })
        let sheet = try #require(window.attachedSheet)
        #expect(await eventually(in: sheet) { sheet.speaks("The certificate of jira.acme.test changed") })
        #expect(sheet.speaks("Trusted until now") && sheet.speaks("Shown now"))
        let old = Fixture.certificate().fingerprint
        #expect(Self.values(of: "SHA-256", in: sheet) == ["\(old), no longer shown", shown.certificate.fingerprint])
        #expect(Self.values(of: "Issued by", in: sheet) == ["Acme Internal CA"])
        if answer == "Trust New Certificate" { f.fake.checkErrors[.jira] = nil }
        try sheet.press(answer)
        #expect(await eventually(in: window) { window.attachedSheet == nil })
        if answer == "Cancel" { #expect(f.fake.checkedCertificates.isEmpty) }
      }
      let new = try #require(f.fake.server(.jira))
      #expect(new.id != old.id && new.trustedCertificate == shown.certificate)
      #expect(
        await eventually(in: window) {
          window.speaks("Connected · certificate trusted in Kanban only · checked just now")
        })
    }
  }

  @Test func aRefusedCertificateIsReviewedAndTrustedWithTheConnectionsToken() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let jira = f.fake.add(.jira, Fixture.jira)
    let refused = Fixture.refused()
    f.fake.checkErrors[.jira] = .UntrustedCertificate(message: Fixture.untrusted, certificate: refused)
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }

    try await withVoiceOver {
      await f.servers.check()
      #expect(await eventually(in: window) { window.speaks("Review Jira Certificate…") })
      #expect(!window.speaks("Change Jira Token…"))
      try window.press("Review Jira Certificate…")
      #expect(await eventually(in: window) { window.attachedSheet != nil })
      let sheet = try #require(window.attachedSheet)
      #expect(await eventually(in: sheet) { sheet.speaks("Trust the certificate of jira.acme.test") })
      #expect(sheet.speaks(Fixture.untrusted))
      #expect(!sheet.speaks("Trusted until now"))
      #expect(Self.values(of: "SHA-256", in: sheet) == [refused.certificate.fingerprint])
      f.fake.checkErrors[.jira] = nil
      try await Self.pressReturn(in: sheet)
      for _ in 0..<5 { await sheet.update() }
      #expect(f.fake.checkedCertificates.isEmpty, "Return trusts no certificate")
      try sheet.press("Trust Certificate")
      #expect(await eventually(in: window) { window.attachedSheet == nil })
      let trusted = try #require(f.fake.server(.jira))
      #expect(trusted.id != jira.id && trusted.trustedCertificate == refused.certificate)
      #expect(f.fake.sentTokens.isEmpty)
    }
  }

  @Test func thePaneChecksWheneverItShowsAndTheAppBecomesActive() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let jira = f.fake.add(.jira, Fixture.jira)
    let keymap = TemporaryKeymap()
    let (window, settings) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }
    func becomeActive() {
      NotificationCenter.default.post(name: NSApplication.didBecomeActiveNotification, object: NSApp)
    }
    func checks(_ count: Int) async -> Bool {
      await eventually(in: window) { f.fake.checkedSystems.count == count && f.servers.lastCheck(of: jira) != nil }
    }

    #expect(await eventually(in: window) { f.servers.servers != nil }, "the search needs the servers")
    becomeActive()
    // Each read takes as long as the one before a check that should not come.
    for _ in 0..<5 {
      await window.update()
      await f.servers.read()
    }
    #expect(f.fake.checkedSystems.isEmpty, "the window is not on screen")

    window.reportShown()
    #expect(await checks(1))
    becomeActive()
    #expect(await checks(2))
    settings.history.visit(.general)
    await window.update()
    becomeActive()
    await window.update()
    settings.history.visit(.issues)
    #expect(await checks(3))
  }

  @Test func connectShowsTheServerAndChangeTokenKeepsItsAddress() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.speaks("Connect Jira…") })
      try window.press("Connect Jira…")
      #expect(await eventually(in: window) { window.attachedSheet.map(Self.addressHasTheKeyboard) == true })
      let sheet = try #require(window.attachedSheet)
      let address = try #require(sheet.firstResponder as? NSTextView)
      address.insertText("jira.acme.test", replacementRange: address.selectedRange())
      address.insertNewline(nil)
      #expect(await eventually(in: sheet) { Self.tokenHasTheKeyboard(in: sheet) }, "Return goes to the empty field")
      let token = try #require(sheet.firstResponder as? NSTextView)
      token.insertText(Fixture.typed, replacementRange: token.selectedRange())
      await sheet.update()
      token.insertNewline(nil)
      #expect(await eventually(in: window) { window.attachedSheet == nil })
      #expect(await eventually(in: window) { window.speaks("Connected · checked just now") })
      let first = try #require(f.fake.server(.jira))

      try window.press("Change Jira Token…")
      #expect(await eventually(in: window) { window.attachedSheet.map(Self.tokenHasTheKeyboard) == true })
      let change = try #require(window.attachedSheet)
      let fields = Self.fields(in: try #require(change.contentView)).map(\.stringValue)
      #expect(fields == [Fixture.jira, ""])
      try await Self.press(53, "\u{1b}", in: change)
      #expect(await eventually(in: window) { window.attachedSheet == nil })
      #expect(f.fake.server(.jira) == first)
    }
  }

  private static func fields(in view: NSView) -> [NSTextField] {
    [view as? NSTextField].compactMap(\.self).filter(\.isEditable) + view.subviews.flatMap { fields(in: $0) }
  }

  @Test(.opensHolds) func escapeDuringACheckClosesTheSheetAndSavesNothing() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let answers = Hold()
    f.fake.connects = answers
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.speaks("Connect Gitea…") })
      try window.press("Connect Gitea…")
      #expect(await eventually(in: window) { window.attachedSheet.map(Self.addressHasTheKeyboard) == true })
      let sheet = try #require(window.attachedSheet)
      try await Self.enter([Fixture.gitea, Fixture.typed], in: sheet)
      #expect(await eventually(in: sheet) { answers.arrivals == 1 })
      #expect(await eventually(in: sheet) { sheet.speaks("Connecting to git.acme.test:3000…") })
      #expect(sheet.isEnabled("Connect") == false)
      #expect(sheet.isEnabled("Cancel") == true)

      try await Self.press(53, "\u{1b}", in: sheet)
      #expect(await eventually(in: window) { window.attachedSheet == nil })
      answers.open()
      #expect(await eventually(in: window) { f.fake.connectAnswers == 1 })
      await f.servers.check()
      await window.update()
      #expect(f.fake.server(.gitea) == nil)
      #expect(window.speaks("Connect Gitea…"))
    }
  }

  @Test(arguments: [true, false])
  func theTokenGoesWithTheSheet(cancelled: Bool) async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = f.filledSheet(.jira, Fixture.jira)
    let window = Self.sheetWindow(sheet)
    defer { window.close() }
    await window.update()
    #expect(sheet.token == Fixture.typed)
    if cancelled {
      try await Self.press(53, "\u{1b}", in: window)
    } else {
      window.contentView = NSView()
    }
    #expect(await eventually(in: window) { sheet.token.isEmpty })
  }

  @Test func theSheetWarnsAboutAnUnencryptedAddressAndOpensThePageForATokenOfAServer() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = IssueServerSheetModel(.gitea, servers: f.servers)
    var opened: [URL] = []
    let window = Self.sheetWindow(sheet) { opened.append($0) }
    defer { window.close() }
    let warning = "This address isn’t encrypted. Anyone on the network could read the token."

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.isEnabled("Open that page") == false })
      #expect(window.isEnabled("Connect") == false)
      #expect(!window.speaks(warning))

      sheet.address = Fixture.gitea
      #expect(await eventually(in: window) { window.speaks(warning) })
      #expect(window.isEnabled("Open that page") == true)
      #expect(window.isEnabled("Connect") == false)
      try window.press("Open that page")
      #expect(opened.map(\.absoluteString) == ["\(Fixture.gitea)/user/settings/applications"])

      sheet.token = Fixture.typed
      #expect(await eventually(in: window) { window.isEnabled("Connect") == true }, "the warning stops nothing")
      sheet.address = "https://git.acme.test"
      #expect(await eventually(in: window) { !window.speaks(warning) })
      sheet.address = "http://git.acme.test"
      #expect(await eventually(in: window) { window.speaks(warning) })
      sheet.address = "http://localhost:3000"
      #expect(await eventually(in: window) { !window.speaks(warning) }, "nothing leaves this Mac")
    }
  }

  @Test(.opensHolds) func aFailureStaysInTheSheetAndGivesItsFieldTheKeyboard() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let keychain = Hold()
    f.fake.saves = keychain
    let sheet = f.filledSheet(.jira, Fixture.jira)
    let window = Self.sheetWindow(sheet)
    defer { window.close() }

    try await withVoiceOver {
      #expect(await eventually(in: window) { Self.addressHasTheKeyboard(in: window) })
      f.fake.connectError = .Token(message: "Jira refused the token.")
      try await Self.press(36, "\r", in: window)
      #expect(await eventually(in: window) { window.speaks("Jira refused the token.") })
      #expect(await eventually(in: window) { Self.tokenHasTheKeyboard(in: window) })

      f.fake.connectError = .Address(message: "jira.acme.test didn’t answer like a Jira server.")
      try await Self.press(36, "\r", in: window)
      #expect(await eventually(in: window) { window.speaks("jira.acme.test didn’t answer like a Jira server.") })
      #expect(!window.speaks("Jira refused the token."))
      #expect(await eventually(in: window) { Self.addressHasTheKeyboard(in: window) })

      f.fake.connectError = .Other(message: "jira.acme.test didn’t answer.")
      try #require(window.firstResponder as? NSTextView).insertTab(nil)
      #expect(await eventually(in: window) { Self.tokenHasTheKeyboard(in: window) })
      try await Self.press(36, "\r", in: window)
      #expect(await eventually(in: window) { window.speaks("jira.acme.test didn’t answer.") })
      #expect(await eventually(in: window) { Self.tokenHasTheKeyboard(in: window) }, "the keyboard stays where it was")

      f.fake.connectError = nil
      try await Self.press(36, "\r", in: window)
      #expect(await eventually(in: window) { keychain.arrivals == 1 })
      #expect(await eventually(in: window) { window.isEnabled("Cancel") == false }, "the write can’t be taken back")
      keychain.open()
      #expect(await eventually(in: window) { f.servers.servers?[.jira] != nil })
    }
  }

  @Test(.opensHolds) func escapeLeavesTheSheetOpenDuringTheSave() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let keychain = Hold()
    f.fake.saves = keychain
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.speaks("Connect Jira…") })
      try window.press("Connect Jira…")
      #expect(await eventually(in: window) { window.attachedSheet.map(Self.addressHasTheKeyboard) == true })
      let sheet = try #require(window.attachedSheet)
      try await Self.enter([Fixture.jira, Fixture.typed], in: sheet)
      #expect(await eventually(in: sheet) { keychain.arrivals == 1 })
      #expect(await eventually(in: sheet) { sheet.isEnabled("Cancel") == false })
      let unusedKeys = UnusedKeys()
      let sounds = AlertSounds()
      sounds.count(pastTheKeysOf: sheet, takenBy: unusedKeys)
      for key: TypedKey in [.escape, .returnKey, .letter] {
        let press = try key.event(in: sheet)
        if !sheet.performKeyEquivalent(with: press) { sheet.sendEvent(press) }
      }
      for _ in 0..<5 { await window.update() }
      #expect(window.attachedSheet === sheet)
      #expect(sounds.count == 0)

      keychain.open()
      #expect(await eventually(in: window) { window.attachedSheet == nil })
      #expect(f.fake.server(.jira) != nil)
    }
  }

  @Test(.opensHolds) func aDisconnectBlocksTheButtonsAndShowsItsFailure() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    f.fake.add(.jira, Fixture.jira)
    f.fake.add(.gitea, Fixture.gitea)
    let keychain = Hold()
    f.fake.disconnections = keychain
    f.fake.disconnectError = .Other(message: "The keychain is locked.")
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }
    let buttons = ["Change Jira Token…", "Disconnect Jira…"]

    try await withVoiceOver {
      #expect(await eventually(in: window) { buttons.allSatisfy { window.isEnabled($0) == true } })
      let disconnect = Task { await f.servers.disconnect(.jira) }
      #expect(await eventually(in: window) { keychain.arrivals == 1 })
      #expect(await eventually(in: window) { buttons.allSatisfy { window.isEnabled($0) == false } })
      #expect(window.isEnabled("Disconnect Gitea…") == true)
      keychain.open()
      await disconnect.value
      #expect(await eventually(in: window) { window.speaks("Not disconnected. The keychain is locked.") })
      #expect(await eventually(in: window) { buttons.allSatisfy { window.isEnabled($0) == true } })
    }
  }

  @Test(arguments: [SettingsRowID.issueServer(.gitea), .linkedTasks(.jira), .linkedTasks(.gitea), .suggestIssues])
  func aSearchResultScrollsToItsRow(row: SettingsRowID) async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    f.fake.add(.jira, Fixture.jira)
    f.fake.add(.gitea, Fixture.gitea)
    await f.board.refresh()
    await f.servers.read()
    let target = ScrollTarget()
    let settings = SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: MemoryDefaults())
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 560, height: 120), styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: ScrolledPane(settings: settings, issues: f.servers, target: target))
    defer { window.close() }
    func offset() -> CGFloat? {
      window.contentView.flatMap { Self.first(NSScrollView.self, in: $0) }?.contentView.bounds.minY
    }

    #expect(await eventually(in: window) { offset() != nil })
    let top = try #require(offset())
    target.row = row
    #expect(await eventually(in: window) { target.row == nil })
    #expect(await eventually(in: window) { offset().map { $0 > top } == true })
  }

  @Test func theSwitchTurnsSuggestionsOffAndOn() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let keymap = TemporaryKeymap()
    let (window, settings) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }
    func toggle() -> NSSwitch? { window.contentView.flatMap { Self.first(NSSwitch.self, in: $0) } }
    #expect(await eventually(in: window) { toggle()?.state == .on })
    for on in [false, true] {
      toggle()?.performClick(nil)
      #expect(await eventually(in: window) { settings.suggestsIssues == on && toggle()?.state == (on ? .on : .off) })
    }
  }

  @Test func disconnectAsksFirst() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    f.fake.add(.gitea, Fixture.gitea)
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.speaks("Disconnect Gitea…") })
      for answer in ["Cancel", "Disconnect"] {
        try window.press("Disconnect Gitea…")
        #expect(await eventually(in: window) { window.attachedSheet != nil })
        let alert = try #require(window.attachedSheet?.contentView)
        #expect(Self.texts(in: alert).contains("Disconnect Gitea?"))
        let message =
          "Kanban deletes the token for git.acme.test:3000 from your macOS keychain. The links and their last known values stay."
        #expect(Self.texts(in: alert).contains(message))
        try #require(Self.buttons(in: alert).first { $0.title == answer }, "no \(answer)").performClick(nil)
        #expect(await eventually(in: window) { window.attachedSheet == nil })
        if answer == "Cancel" { #expect(f.fake.server(.gitea) != nil) }
      }
      #expect(await eventually(in: window) { window.speaks("Connect Gitea…") })
      #expect(f.fake.server(.gitea) == nil)
    }
  }

  @Test func thePaneIsNamedForPullRequestsTooAndWarnsAboutATokenThatCannotReadThem() async throws {
    let f = try Fixture(pullProblems: [.gitea: .noPermission])
    defer { f.directory.remove() }
    f.fake.add(.jira, Fixture.jira)
    f.fake.add(.gitea, Fixture.gitea)
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }
    func warns() -> Bool { window.spoken.contains { $0.text.contains("This token can’t read pull requests") } }

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.speaks("git.acme.test:3000") })
      #expect(window.title == "Issues & Pull Requests")
      #expect(!warns(), "the board was not read yet")
      await f.board.refresh()
      #expect(await eventually(in: window) { warns() })
      #expect(window.spoken.contains { $0.text.contains("Give a new token repository: Read as well as issue: Read") })
      #expect(window.speaks("Show pull requests from the task’s branches"))
      #expect(window.spoken.contains { $0.text.hasPrefix("Kanban only reads. It never comments, approves, merges") })

      try f.fake.disconnect(system: .gitea)
      await f.servers.read()
      #expect(await eventually(in: window) { !warns() }, "only on the Gitea row")
    }
  }

  @Test func theGitHubRowOffersPullRequestsAndChecksAndWarnsAboutItsOwnToken() async throws {
    let f = try Fixture(pullProblems: [.github: .noPermission])
    defer { f.directory.remove() }
    f.fake.add(.gitea, Fixture.gitea)
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }
    let problem = "This token can’t read some pull requests or their checks"
    let remedy =
      "Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it"

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.isEnabled("Connect GitHub…") == true })
      #expect(window.speaks("Show pull requests and checks from github.com"))
      #expect(window.speaks("GitHub"))

      f.fake.add(.github, "https://github.com")
      await f.servers.read()
      await f.board.refresh()
      #expect(await eventually(in: window) { window.speaks("github.com") })
      #expect(!window.speaks("Show pull requests and checks from github.com"))
      #expect(await eventually(in: window) { window.spoken.contains { $0.text.contains(problem) } })
      #expect(window.spoken.contains { $0.text.contains(remedy) })
      #expect(!window.spoken.contains { $0.text.contains("This token can’t read pull requests") }, "not on Gitea")
      #expect(!window.speaks("Tasks linked to GitHub"))

      try window.press("Disconnect GitHub…")
      #expect(await eventually(in: window) { window.attachedSheet != nil })
      let alert = try #require(window.attachedSheet?.contentView)
      #expect(Self.texts(in: alert).contains("Disconnect GitHub?"))
      let message =
        "Kanban deletes the token for github.com from your macOS keychain. The pull requests stay with their last known values."
      #expect(Self.texts(in: alert).contains(message))
      try #require(Self.buttons(in: alert).first { $0.title == "Cancel" }).performClick(nil)
      #expect(await eventually(in: window) { window.attachedSheet == nil })
    }
  }

  @Test func theGitHubSheetAsksOnlyForATokenAndOpensThePageForAClassicOne() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = IssueServerSheetModel(.github, servers: f.servers)
    var opened: [URL] = []
    let window = Self.sheetWindow(sheet) { opened.append($0) }
    defer { window.close() }

    try await withVoiceOver {
      #expect(await eventually(in: window) { window.speaks("Connect to GitHub") })
      #expect(!window.speaks("Server address"))
      #expect(window.speaks("Personal access token"))
      #expect(window.spoken.contains { $0.text.contains("GitHub doesn’t let a fine-grained token read checks.") })
      #expect(window.spoken.contains { $0.text.hasPrefix("A token with the repo scope can also change your repositories.") })
      #expect(window.isEnabled("Connect") == false)
      try window.press("Open that page")
      #expect(opened.map(\.absoluteString) == ["https://github.com/settings/tokens/new?description=Kanban&scopes=repo"])
      sheet.token = Fixture.typed
      #expect(await eventually(in: window) { window.isEnabled("Connect") == true })
    }
  }

  @Test func theSwitchShowsPullRequestsFromBranchesOrNotAndSaysWhyItDidNotChange() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let keymap = TemporaryKeymap()
    let (window, _) = Self.settingsWindow(f, keymap: keymap.keymap)
    defer { window.close() }
    func switches(in view: NSView) -> [NSSwitch] { [view as? NSSwitch].compactMap(\.self) + view.subviews.flatMap(switches) }
    func toggle() -> NSSwitch? { window.contentView.flatMap { switches(in: $0).dropFirst().first } }
    #expect(await eventually(in: window) { toggle()?.state == .on })
    toggle()?.performClick(nil)
    #expect(await eventually(in: window) { !f.fake.savedPullsFromBranches && toggle()?.state == .off })

    f.fake.pullsSettingError = .Other(message: "issue-servers.json is locked")
    toggle()?.performClick(nil)
    #expect(await eventually(in: window) { f.servers.pullsSettingError != nil })
    #expect(f.servers.pullsSettingError == "Not changed. issue-servers.json is locked")
    #expect(f.announced.texts == ["issue-servers.json is locked"])
    #expect(await eventually(in: window) { toggle()?.state == .off })
    #expect(!f.fake.savedPullsFromBranches)
  }
}
