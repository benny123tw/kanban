import Foundation
import KanbanBindings
import SwiftUI

/// Where the user files a session, which is also where a question about it shows.
public enum FilingSurface: Equatable, Sendable {
  case board, popover
}

/// Asks whether the other sessions on a feature branch join the task that one of them is filed under.
public struct BranchQuestion: Identifiable, Equatable, Sendable {
  public let id = UUID()
  let surface: FilingSurface
  let sessionKey: String
  let repoID: String
  let branch: String
  let others: Int

  var title: String { "Include other sessions on “\(branch)”?" }

  var message: String {
    let sessions =
      others == 1 ? "1 other session on this branch has no task." : "\(others) other sessions on this branch have no task."
    return "\(sessions) If you include all, later sessions on the branch join too."
  }

  static let onlyThisLabel = "Only This Session"
  var includeLabel: String { "Include All \(others + 1)" }
  var wholeBranch: BranchChoice { .wholeBranch(repoId: repoID, branch: branch) }
}

struct BranchQuestionAlert: ViewModifier {
  let model: BoardModel

  func body(content: Content) -> some View {
    let question = model.branchQuestion(on: .board)
    content.alert(
      question?.title ?? "",
      // Each button answers for itself, because SwiftUI can clear this before it runs the button's action.
      isPresented: Binding(get: { question != nil }, set: { _ in }),
      presenting: question
    ) { question in
      Button(BranchQuestion.onlyThisLabel) { model.answer(question, with: .onlyThisSession) }
        .keyboardShortcut(.defaultAction)
      Button(question.includeLabel) { model.answer(question, with: question.wholeBranch) }
      Button("Cancel", role: .cancel) { model.answer(question, with: nil) }
    } message: { question in
      Text(question.message)
    }
  }
}

/// The popover asks in its own window, because it closes when another window takes the keyboard.
struct BranchQuestionRow: View {
  let question: BranchQuestion
  let model: BoardModel

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      VStack(alignment: .leading, spacing: 4) {
        Text(question.title).font(Theme.Font.title)
        Text(question.message).font(Theme.Font.small).foregroundStyle(Theme.inkSecondary)
      }
      .fixedSize(horizontal: false, vertical: true)
      HStack(spacing: 6) {
        Spacer(minLength: 0)
        Button("Cancel") { model.answer(question, with: nil) }
          .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 26))
        Button(question.includeLabel) { model.answer(question, with: question.wholeBranch) }
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: 26))
        Button(BranchQuestion.onlyThisLabel) { model.answer(question, with: .onlyThisSession) }
          .buttonStyle(KanbanButtonStyle(kind: .primary, height: 26))
          .keyboardShortcut(.defaultAction)
      }
    }
    .accessibilityElement(children: .contain)
  }
}
