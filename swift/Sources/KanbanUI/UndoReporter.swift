import AppKit
import SwiftUI

extension View {
  /// AppKit's field editor posts no text change for an undo or a redo, and a SwiftUI text field updates its binding
  /// only on a text change. While `focused` says that the field has the keyboard, this posts the change for the field
  /// editor of the view's own window, so an undo or a redo reaches the binding as typing does. For a `searchable`
  /// field, apply it to the view that the field searches.
  func reportsUndo(while focused: Bool) -> some View {
    background(UndoReporter(fieldFocused: focused))
  }
}

private struct UndoReporter: NSViewRepresentable {
  let fieldFocused: Bool

  func makeNSView(context: Context) -> ReportingView { ReportingView() }

  func updateNSView(_ view: ReportingView, context: Context) {
    view.fieldFocused = fieldFocused
  }

  final class ReportingView: NSView {
    var fieldFocused = false
    private var observers: [NSObjectProtocol] = []

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      observers.forEach(NotificationCenter.default.removeObserver)
      observers =
        window == nil
        ? []
        : [NSNotification.Name.NSUndoManagerDidUndoChange, .NSUndoManagerDidRedoChange].map { name in
          NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] notification in
            guard let undoManager = notification.object as? UndoManager else { return }
            let sender = ObjectIdentifier(undoManager)
            MainActor.assumeIsolated { self?.report(from: sender) }
          }
        }
    }

    private func report(from undoManager: ObjectIdentifier) {
      guard fieldFocused, let editor = window?.firstResponder as? NSTextView,
        editor.undoManager.map(ObjectIdentifier.init) == undoManager
      else { return }
      editor.didChangeText()
    }
  }
}
