import KanbanBindings
import SwiftUI

struct WarningGlyph: View {
  var size: CGFloat = 10.5

  var body: some View {
    Image(systemName: "exclamationmark.triangle.fill")
      .font(.system(size: size))
      .foregroundStyle(Theme.warning)
      .accessibilityHidden(true)
  }
}

extension Text {
  init(_ text: CodeText, code: Font) {
    var attributed = AttributedString()
    for part in text.parts {
      switch part {
      case .words(let words):
        attributed += AttributedString(words)
      case .code(let name):
        var run = AttributedString(name)
        run.font = code
        attributed += run
      }
    }
    self.init(attributed)
  }
}

struct CardWarningLine: View {
  let warning: TaskWarning
  let others: Int
  let now: UInt64
  let openTask: (String) -> Void
  @State private var hovering = false

  var body: some View {
    HStack(spacing: 6) {
      if let task = warning.otherTask {
        // The card is a button too. The inner one takes the clicks on it.
        Button { openTask(task) } label: { words.contentShape(Rectangle().inset(by: -4)) }
          .buttonStyle(.plain)
          .pointerStyle(.link)
          .onHover { hovering = $0 }
      } else {
        words
      }
      if others > 0 {
        Text("+\(others)")
          .font(Theme.Font.small)
          .foregroundStyle(Theme.inkTertiary)
          .fixedSize()
          .help("\(others) more in the task’s detail")
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .accessibilityHidden(true)
  }

  private var words: some View {
    HStack(spacing: 6) {
      WarningGlyph()
      Text(warning.cardText)
        .font(Theme.Font.issueKey)
        .foregroundStyle(hovering ? Theme.ink : Theme.inkBody)
        .underline(hovering)
        .lineLimit(1)
        .truncationMode(.tail)
    }
    .help(warning.cardHelp(now: now))
  }
}

struct ChangedFilesBox: View {
  let files: ChangedFileList

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      ForEach(files.lines, id: \.self) { line in
        HStack(alignment: .firstTextBaseline, spacing: 10) {
          Text(line.marker).foregroundStyle(Theme.inkTertiary).frame(width: 14, alignment: .leading)
          Text(line.path).foregroundStyle(Theme.inkBody).lineLimit(1).truncationMode(.middle)
        }
        .accessibilityElement(children: .combine)
      }
      if let more = files.more {
        Text(more).foregroundStyle(Theme.inkTertiary).padding(.leading, 24)
      }
    }
    .font(Theme.Font.mono)
    .textSelection(.enabled)
    .padding(.horizontal, 12)
    .padding(.vertical, 9)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(RoundedRectangle(cornerRadius: 7).fill(Theme.field))
    .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(Theme.cardBorder))
  }
}

struct WarningBoxView: View {
  let box: DetailProjection.WarningBox
  let openTask: ((String) -> Void)?

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 10) {
      WarningGlyph(size: 12)
      VStack(alignment: .leading, spacing: 3) {
        Text(box.title, code: Theme.Font.propertyMono)
          .font(Theme.Font.title)
          .foregroundStyle(Theme.ink)
        Text(box.body, code: Theme.Font.propertyMono)
          .font(Theme.Font.body)
          .foregroundStyle(Theme.inkSecondary)
        if let files = box.files {
          ChangedFilesBox(files: files).padding(.top, 6)
        }
      }
      .fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: .infinity, alignment: .leading)
      .accessibilityElement(children: .combine)
      if let task = box.openTask {
        Button("Open \(task)") { openTask?(task) }
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
          .disabled(openTask == nil)
      }
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 12)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).fill(Theme.card))
    .overlay(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).strokeBorder(Theme.cardBorder))
  }
}

struct DoneSheet: View {
  let question: DoneQuestion
  let model: BoardModel
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(question.title)
        .font(Theme.Font.heading)
        .padding(.bottom, 4)
        .accessibilityAddTraits(.isHeader)
      ForEach(question.folders) { folder in
        VStack(alignment: .leading, spacing: 8) {
          Text(folder.lead, code: Theme.Font.propertyMono)
            .font(Theme.Font.body)
            .foregroundStyle(Theme.inkNav)
            .fixedSize(horizontal: false, vertical: true)
          if let files = folder.files {
            ChangedFilesBox(files: files)
          }
        }
        .padding(.bottom, 4)
      }
      if let footnote = question.footnote {
        Text(footnote)
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
          .fixedSize(horizontal: false, vertical: true)
      }
      HStack(spacing: 8) {
        Spacer()
        Button("Mark Done Anyway") {
          let question = question
          Task { await model.markDone(question) }
        }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        Button("Cancel") { dismiss() }
          .buttonStyle(KanbanButtonStyle(kind: .primary))
          .keyboardShortcut(.defaultAction)
      }
      .padding(.top, 12)
    }
    .padding(20)
    .frame(width: ProjectSheet.width)
    .background(Theme.card)
    .background {
      // Cancel answers Return, and a button takes one key, so Esc needs a button of its own.
      Button("Cancel") { dismiss() }
        .keyboardShortcut(.cancelAction)
        .hidden()
        .accessibilityHidden(true)
    }
  }
}
