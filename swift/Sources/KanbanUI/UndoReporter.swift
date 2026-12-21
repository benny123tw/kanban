import AppKit
import SwiftUI

extension View {
  /// AppKit's field editor posts no text change for an undo or a redo, and a SwiftUI text field updates its binding
  /// only on a text change. While `focused` says that the field has the keyboard, this posts the change for the field
  /// editor of the view's own window, so an undo or a redo reaches the binding as typing does. It doesn't suit a
  /// `searchable` field: SwiftUI writes each change of the query back into the field as an undo step, and after an
  /// undo that write clears the redo stack.
  func reportsUndo(while focused: Bool) -> some View {
    background(UndoReporter(fieldFocused: focused))
  }

  /// AppKit records what the user types in a secure field for Undo as it does for any other field. This stops that for
  /// the secure fields of the view's own window.
  func keepsSecretsOutOfUndo() -> some View { background(SecretUndoBlocker()) }
}

private struct UndoReporter: NSViewRepresentable {
  let fieldFocused: Bool

  func makeNSView(context: Context) -> ReportingView { ReportingView() }

  func updateNSView(_ view: ReportingView, context: Context) {
    view.fieldFocused = fieldFocused
  }

  static func dismantleNSView(_ view: ReportingView, coordinator: ()) {
    view.stopObserving()
  }

  final class ReportingView: NSView {
    var fieldFocused = false
    private var observers: [NSObjectProtocol] = []

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      stopObserving()
      guard window != nil else { return }
      observers = [NSNotification.Name.NSUndoManagerDidUndoChange, .NSUndoManagerDidRedoChange].map { name in
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] notification in
          guard let undoManager = notification.object as? UndoManager else { return }
          let sender = ObjectIdentifier(undoManager)
          MainActor.assumeIsolated { self?.report(from: sender) }
        }
      }
    }

    func stopObserving() {
      observers.forEach(NotificationCenter.default.removeObserver)
      observers = []
    }

    private func report(from undoManager: ObjectIdentifier) {
      guard fieldFocused, let editor = window?.firstResponder as? NSTextView,
        editor.undoManager.map(ObjectIdentifier.init) == undoManager
      else { return }
      editor.didChangeText()
    }
  }
}

private struct SecretUndoBlocker: NSViewRepresentable {
  func makeNSView(context: Context) -> BlockingView { BlockingView() }
  func updateNSView(_ view: BlockingView, context: Context) {}

  final class BlockingView: NSView {
    private var observation: NSKeyValueObservation?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// The observation runs as the field takes the keyboard, so it comes before the first key.
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      observation = window?.observe(\.firstResponder, options: .old) { window, change in
        MainActor.assumeIsolated {
          // The field hands the keyboard to its editor, which has no delegate yet.
          guard change.oldValue is NSSecureTextField, let editor = window.firstResponder as? NSTextView else { return }
          editor.allowsUndo = false
        }
      }
    }
  }
}
