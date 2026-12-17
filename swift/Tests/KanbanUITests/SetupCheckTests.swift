import AppKit
import SwiftUI
import Testing

@testable import KanbanUI

/// The setup guide in an offscreen window, with its checks slowed until one takes days. A check that draws itself
/// is then still missing long after its step appeared, and one that was already there is complete.
@MainActor
@Suite(.serialized, .endsHangs) struct SetupCheckTests {
  @MainActor struct Hosted {
    let window: NSWindow
    let model: SetupModel

    func close() { window.close() }

    func skip() async {
      model.skip()
      await window.update()
    }

    /// Presses the primary button, as a person would, after the guide has drawn the last change.
    func primary() async {
      await model.primary()
      await window.update()
    }

    /// How much green the guide shows, in whole 16 pt checks.
    func checks() async throws -> Double { try await green().checks }

    func green() async throws -> (checks: Double, area: CGRect) {
      try await count { red, green, blue in green > red + 60 && green > blue + 40 }
    }

    /// Error text, and the marks for failures, unless they are dimmed.
    func red() async throws -> Double {
      try await count { red, green, blue in red > green + 90 && red > blue + 90 && green < blue + 40 }.checks
    }

    private func count(_ matches: @escaping @Sendable (Int, Int, Int) -> Bool) async throws -> (
      checks: Double, area: CGRect
    ) {
      await window.update()
      let host = try #require(window.contentView)
      // Twice the size on every display: a check that has only started is a dot too faint to count at 1x.
      let scale = 2
      let picture = try #require(
        NSBitmapImageRep(
          bitmapDataPlanes: nil, pixelsWide: Int(host.bounds.width) * scale,
          pixelsHigh: Int(host.bounds.height) * scale, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
          isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
      picture.size = host.bounds.size
      host.cacheDisplay(in: host.bounds, to: picture)
      let rowBytes = picture.bytesPerRow
      let pixels = Data(bytes: try #require(picture.bitmapData), count: rowBytes * picture.pixelsHigh)
      let (count, area) = await Self.count(matches, in: pixels, rowBytes: rowBytes, width: picture.pixelsWide)
      let point = 1 / CGFloat(scale)
      return (
        Double(count) / Double(scale * scale * 180), area.applying(CGAffineTransform(scaleX: point, y: point))
      )
    }

    /// Off the main actor, which every suite's tests share. A debug build takes most of a second to look at each of
    /// the picture's four million pixels, so this skips a row that repeats the one above and a pixel that repeats the
    /// one before.
    @concurrent nonisolated private static func count(
      _ matches: @Sendable (Int, Int, Int) -> Bool, in pixels: Data, rowBytes: Int, width: Int
    ) async -> (Int, CGRect) {
      var count = 0
      var area = CGRect.null
      pixels.withUnsafeBytes { bytes in
        guard let base = bytes.baseAddress else { return }
        var inRow = 0
        var columns = CGRect.null
        for row in 0..<bytes.count / rowBytes {
          let start = base + row * rowBytes
          if row == 0 || memcmp(start, start - rowBytes, width * 4) != 0 {
            (inRow, columns) = Self.matches(matches, inRowAt: start.assumingMemoryBound(to: UInt32.self), width: width)
          }
          count += inRow
          area = area.union(columns.offsetBy(dx: 0, dy: CGFloat(row)))
        }
      }
      return (count, area)
    }

    nonisolated private static func matches(
      _ matches: (Int, Int, Int) -> Bool, inRowAt colors: UnsafePointer<UInt32>, width: Int
    ) -> (Int, CGRect) {
      var count = 0
      var first: Int?
      var last = 0
      var previous = ~colors[0]
      var matched = false
      var column = 0
      while column < width {
        let color = colors[column]
        if color != previous {
          previous = color
          matched = matches(Int(color & 0xff), Int(color >> 8 & 0xff), Int(color >> 16 & 0xff))
        }
        if matched {
          count += 1
          first = first ?? column
          last = column
        }
        column += 1
      }
      return (count, first.map { CGRect(x: $0, y: 0, width: last + 1 - $0, height: 1) } ?? .null)
    }
  }

  private func host(_ service: FakeSetupService, speed: Double = 0.000_001, reduceMotion: Bool = false) async -> Hosted {
    _ = NSApplication.shared
    let model = SetupModel(service: service) { _ in }
    let window = NSWindow(
      contentRect: NSRect(origin: .zero, size: Theme.Metric.windowDefault), styleMask: [.titled], backing: .buffered,
      defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = NSAppearance(named: .darkAqua)
    let root = SetupGuideView(model: model)
      .environment(\.checkSpeed, speed)
      .environment(\._accessibilityReduceMotion, reduceMotion)
    let host = NSHostingView(rootView: root)
    host.sizingOptions = []
    window.contentView = host
    await window.update()
    return Hosted(window: window, model: model)
  }

  private func installedService() -> FakeSetupService {
    let service = FakeSetupService()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .installed) }
    service.authorization = .on
    return service
  }

  @Test func eachNewResultDrawsItsCheck() async throws {
    let hosted = await host(FakeSetupService())
    defer { hosted.close() }
    let model = hosted.model

    await hosted.primary()
    #expect(model.step == .tools)
    await hosted.primary()
    #expect(model.tools.map(\.state) == [.installed, .installed] && model.pathCheck == .found)
    #expect(try await hosted.checks() < 0.5)

    await hosted.primary()
    await hosted.primary()
    #expect(model.step == .review)
    await hosted.primary()
    #expect(model.installResults != nil)
    #expect(try await hosted.checks() < 0.5)

    await hosted.primary()
    #expect(model.step == .workflow)
    model.toggleWorkflow(.codex)
    await hosted.primary()
    #expect(model.workflow.installed == [.codex])
    #expect(try await hosted.checks() < 0.5)

    await hosted.primary()
    await hosted.primary()
    #expect(model.step == .notify && model.notifications == .on)
    #expect(try await hosted.checks() < 0.5)
  }

  @Test func theChecksEndUpComplete() async throws {
    let hosted = await host(FakeSetupService(), speed: 1000)
    defer { hosted.close() }
    await hosted.primary()
    #expect(try await hosted.checks() == 0)
    await hosted.primary()
    #expect(try await eventually { try await hosted.checks() > 2.5 })
  }

  /// Installing hooks shortens the text above the cards, so they move up as the check starts.
  @Test func aCheckIsDrawnInPlaceWhenItsRowMoves() async throws {
    var areas: [CGRect] = []
    for speed in [0.001, 1000] {
      let hosted = await host(FakeSetupService(), speed: speed)
      defer { hosted.close() }
      for _ in 0..<5 { await hosted.primary() }
      #expect(hosted.model.installResults != nil)
      let drawn = speed > 1 ? 0.8 : 0
      #expect(try await eventually { try await hosted.checks() > drawn })
      areas.append(try await hosted.green().area)
    }
    #expect(!areas[0].isNull && areas[1].insetBy(dx: -1, dy: -1).contains(areas[0]), "\(areas)")
  }

  @Test func goingBackShowsFinishedChecksAtOnce() async throws {
    let service = FakeSetupService()
    let hosted = await host(service)
    defer { hosted.close() }
    let model = hosted.model
    for _ in 0..<3 { await hosted.primary() }
    #expect(model.step == .agents)
    await hosted.window.update()

    model.back()
    #expect(model.step == .tools)
    #expect(try await eventually { try await hosted.checks() > 2.5 })

    for _ in 0..<4 { await hosted.primary() }
    #expect(model.step == .workflow)
    model.toggleWorkflow(.claude)
    for _ in 0..<3 { await hosted.primary() }
    #expect(model.step == .notify && model.notifications == .on)
    service.authorization = .on
    model.back()
    await hosted.window.update()
    #expect(model.step == .workflow)
    #expect(try await eventually { try await hosted.checks() > 0.8 })
    model.back()
    #expect(model.step == .review)
    #expect(try await eventually { try await hosted.checks() > 0.8 })
    await hosted.primary()
    await hosted.primary()
    #expect(model.step == .notify)
    #expect(try await eventually { try await hosted.checks() > 0.8 })
  }

  @Test func whatWasAlreadySetUpDoesNotDrawItselfAgain() async throws {
    let service = installedService()
    service.pausePathCheck = true
    let hosted = await host(service)
    defer { hosted.close() }
    let model = hosted.model

    let entering = Task { await model.primary() }
    await service.waitForPathCheck()
    let tools = 1.6..<2.5
    #expect(try await eventually { tools.contains(try await hosted.checks()) })
    service.resolvePathCheck(.found)
    await entering.value
    #expect(tools.contains(try await hosted.checks()), "the PATH check just ran, so it draws")

    await hosted.primary()
    #expect(model.step == .agents && model.selected == [.claude, .codex])
    #expect(try await hosted.checks() == 0, "picking an agent is a choice, not a result")
    await hosted.skip()
    #expect(model.step == .workflow)
    #expect(try await hosted.checks() == 0)
    await hosted.skip()
    #expect(model.step == .notify && model.notifications == .on)
    #expect(try await eventually { try await hosted.checks() > 0.8 })
  }

  @Test func failuresAndUnansweredStepsGetNoCheck() async throws {
    let service = FakeSetupService()
    service.nextToolStatuses = ["kan", "kanban-hook"].map { ToolStatus(name: $0, state: .failed("disk full")) }
    service.requestedAuthorization = .off
    let hosted = await host(service, speed: 1000)
    defer { hosted.close() }
    let model = hosted.model
    await hosted.primary()
    await hosted.primary()
    service.nextToolStatuses = nil
    model.skip()
    #expect(model.step == .agents)
    await hosted.skip()
    #expect(model.step == .workflow)
    #expect(try await hosted.checks() == 0)
    await hosted.skip()
    #expect(model.step == .notify)
    #expect(try await hosted.checks() == 0)
    await hosted.primary()
    #expect(model.notifications == .off)
    #expect(try await hosted.checks() == 0)
  }

  @Test func retryingToolsReplacesTheOldErrorWithProgress() async throws {
    let service = FakeSetupService()
    service.nextToolStatuses = ["kan", "kanban-hook"].map { ToolStatus(name: $0, state: .failed("disk full")) }
    let hosted = await host(service, speed: 1000)
    defer { hosted.close() }
    for _ in 0..<2 { await hosted.primary() }
    #expect(try await eventually { try await hosted.red() > 0.3 })

    var during: Double?
    service.nextToolStatuses = nil
    let before = try await hosted.checks()
    service.duringInstall = {
      #expect(try await eventually { try await hosted.checks() > before }, "the arcs are turning")
      during = try await hosted.red()
    }
    await hosted.primary()
    #expect(during == 0)
    #expect(try await eventually { try await hosted.checks() > 2.5 })
  }

  @Test func retryingHooksShowsProgressOnThatAgent() async throws {
    let service = FakeSetupService()
    service.nextHookResults[.codex] = FakeSetupService.agent(.codex, .invalid, error: "Invalid JSON")
    let hosted = await host(service, speed: 1000)
    defer { hosted.close() }
    for _ in 0..<5 { await hosted.primary() }
    #expect(try await eventually { try await hosted.checks() > 0.8 })
    let before = try await hosted.green()
    let error = try await hosted.red()

    var during: Double?
    service.duringInstall = {
      #expect(try await eventually { try await hosted.green().area.maxY > before.area.maxY + 40 })
      // Each red mark is about a third of a check: the one in the header goes, and the one in the callout dims.
      #expect(try await eventually { try await hosted.red() < error - 0.6 })
      during = try await hosted.green().checks
    }
    await hosted.model.retry(.codex)
    let retrying = try #require(during)
    #expect(retrying > before.checks && retrying < before.checks + 0.8)
  }

  @Test func reduceMotionFadesWholeChecksIn() async throws {
    let hosted = await host(FakeSetupService(), speed: 1000, reduceMotion: true)
    defer { hosted.close() }
    await hosted.primary()
    await hosted.primary()
    #expect(try await eventually { try await hosted.checks() > 2.5 })
  }

  /// The large check is drawn on arrival, above rows that are already settled.
  @Test func doneDrawsOnlyTheLargeCheck() async throws {
    let service = installedService()
    service.agents = [FakeSetupService.agent(.claude, .connected), FakeSetupService.agent(.codex, .connected)]
    let hosted = await host(service)
    defer { hosted.close() }
    service.workflow = [FakeSetupService.instructions(.claude, .added), FakeSetupService.instructions(.codex, .added)]
    for _ in 0..<5 { await hosted.primary() }
    #expect(hosted.model.step == .done)
    let checks = try await hosted.checks()
    #expect(checks > 4 && checks < 6)
  }
}
