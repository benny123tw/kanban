import AppKit
import SwiftUI
import Testing

@testable import KanbanUI

@MainActor
@Suite struct SettingsLayoutTests {
  private struct HostedSettings {
    let window: NSWindow
    let split: NSSplitViewController

    var sidebarWidth: CGFloat? {
      split.splitViewItems.first { $0.behavior == .sidebar }?.viewController.view.frame.width
    }

    func settle() {
      for _ in 0..<10 {
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        window.layoutIfNeeded()
      }
    }
  }

  private func host(width: CGFloat, keymap: Keymap, defaults: UserDefaults) throws -> HostedSettings {
    let settings = SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: defaults)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: width, height: 760), styleMask: [.titled, .resizable, .closable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentViewController = NSHostingController(
      rootView: SettingsView(settings: settings, setUpBusy: false) {}.environment(keymap))
    window.setContentSize(NSSize(width: width, height: 760))
    var splitView: NSSplitView?
    for _ in 0..<10 where splitView == nil {
      RunLoop.main.run(until: Date().addingTimeInterval(0.02))
      window.layoutIfNeeded()
      splitView = window.contentView.flatMap(Self.firstSplitView(in:))
    }
    let split = try #require(splitView?.delegate as? NSSplitViewController)
    let hosted = HostedSettings(window: window, split: split)
    hosted.settle()
    return hosted
  }

  private static func firstSplitView(in view: NSView) -> NSSplitView? {
    (view as? NSSplitView) ?? view.subviews.lazy.compactMap(firstSplitView(in:)).first
  }

  @Test(arguments: [Theme.Metric.settingsMinimum.width, 640, Theme.Metric.settingsDefault.width, 1_000])
  func theSidebarKeepsItsWidthAtEveryWindowWidth(width: CGFloat) throws {
    let defaults = try TemporaryDefaults()
    let keymap = try TemporaryKeymap()
    defer { keymap.remove() }
    let hosted = try host(width: width, keymap: keymap.keymap, defaults: defaults.defaults)
    defer { hosted.window.close() }

    #expect(hosted.sidebarWidth == Theme.Metric.settingsSidebarWidth)
  }

  /// Windows saved before #128 restore a narrower sidebar through the split view's autosave.
  @Test func aSavedNarrowSidebarWidensToTheSidebarWidth() throws {
    let defaults = try TemporaryDefaults()
    let keymap = try TemporaryKeymap()
    defer { keymap.remove() }
    let hosted = try host(width: 640, keymap: keymap.keymap, defaults: defaults.defaults)
    defer { hosted.window.close() }
    let name = "KanbanUITests-\(UUID().uuidString)"
    let key = "NSSplitView Subview Frames \(name)"
    UserDefaults.standard.set(
      ["0.000000, 0.000000, 148.000000, 760.000000, NO, NO", "0.000000, 0.000000, 640.000000, 760.000000, NO, NO"],
      forKey: key)
    defer { UserDefaults.standard.removeObject(forKey: key) }

    hosted.split.splitView.autosaveName = name
    hosted.settle()
    #expect(hosted.sidebarWidth == Theme.Metric.settingsSidebarWidth)
  }
}
