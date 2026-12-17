import KanbanBindings
import SwiftUI

struct SessionDetailView: View {
  let model: BoardModel
  let sessionKey: String
  let page: DetailPage<SessionDetail, SessionView>
  let now: UInt64
  let scroll: PageScroll
  /// False for history layers, which offer no actions.
  let interactive: Bool
  let retry: () -> Void

  var body: some View {
    if let projection {
      DetailScaffold(scroll: scroll) { activityFrames in
        MainColumn(detail: projection, model: model, interactive: interactive, activityFrames: activityFrames)
      } properties: {
        PropertiesColumn(detail: projection)
      }
    } else {
      DetailPlaceholder(name: DetailTarget.session(sessionKey).name, failure: page.failure, retry: retry)
    }
  }

  private var projection: SessionDetailProjection? {
    switch page {
    case .loaded(let detail): SessionDetailProjection(detail: detail, now: now)
    case .partial(let session): SessionDetailProjection(session: session, now: now)
    case .failed, .loading: nil
    }
  }
}

private struct MainColumn: View {
  let detail: SessionDetailProjection
  let model: BoardModel
  let interactive: Bool
  let activityFrames: LazyRowFrames
  @State private var namingTask = false

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      DetailTitle(title: detail.title, error: nil) { actions }

      if namingTask, owner == nil {
        NewTaskTitleField(
          sessionKey: detail.id, sessionTitle: detail.title, model: model, placement: .page
        ) { namingTask = false }
          .padding(.top, 14)
      }

      if let next = detail.nextStep {
        VStack(alignment: .leading, spacing: 6) {
          NextStepHeading(next)
          NextStepText(next.text)
        }
        .detailCard()
        .padding(.top, 22)
      }

      DetailHeading("First prompt")
        .padding(.top, 22)
      DetailText(detail.firstPrompt, placeholder: "No prompt recorded.")

      if let recap = detail.recap {
        DetailHeading(recap.heading)
          .padding(.top, 22)
        DetailText(recap.text)
      }

      if let command = detail.resumeCommand {
        DetailHeading("Resume")
          .padding(.top, 22)
        HStack(alignment: .firstTextBaseline, spacing: 16) {
          Text(command)
            .font(Theme.Font.command)
            .foregroundStyle(Theme.inkBody)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
          CopyResumeButton(command: command, subject: detail.name)
        }
      }

      ActivitySection(rows: detail.activity, loading: detail.isLoadingActivity, frames: activityFrames)
    }
  }

  @ViewBuilder private var actions: some View {
    if let owner {
      Button("Open \(owner)") { Task { await model.open(owner) } }
        .disabled(!interactive)
        .help("This session is assigned to \(owner)")
    } else if let place {
      Group {
        AssignMenu(
          sessionKey: detail.id, sessionTitle: detail.title, model: model, surface: .board
        ) { namingTask = true }
          .help("Assign to a new or open task")
        if place == .dismissed {
          Button("Restore") { model.undismiss(sessions: [detail.id]) }
            .help("Return this session to Unassigned")
        } else {
          Button("Dismiss") { model.dismiss(sessions: [detail.id]) }
            .help("Dismiss this session without assigning it")
        }
      }
      .disabled(!interactive || claiming || namingTask)
    }
  }

  private var place: SessionPlace? { model.projection?.session(detail.id)?.place }

  private var claiming: Bool { model.claimingSessions.contains(detail.id) }

  /// The task that has the session. A live board shows this page's own assignment before its write returns and the
  /// task's detail replaces the page, so the actions stay as they were until then.
  private var owner: String? {
    guard case .task(let taskID) = place, !claiming else { return nil }
    return taskID
  }
}

private struct PropertiesColumn: View {
  let detail: SessionDetailProjection

  var body: some View {
    PropertyGrid {
      PropertyRow("Status") {
        HStack(spacing: 8) {
          StatusGlyph(detail.status)
          Text(detail.statusLabel)
        }
      }
      PropertyRow("Agent") { Text(detail.agent) }
      if let folder = detail.folder {
        PropertyRow("Folder") { Text(folder).font(Theme.Font.propertyMono) }
      }
      if let repo = detail.repo {
        PropertyRow("Repo") { Text(repo) }
      }
      if let branch = detail.branch {
        PropertyRow("Branch") { Text(branch).font(Theme.Font.propertyMono) }
      }
      if let worktree = detail.worktree {
        PropertyRow("Worktree") { Text(worktree).font(Theme.Font.propertyMono) }
      }
      PropertyRow("Started") { Text(detail.started) }
      PropertyRow("Last active") { Text(detail.lastActive) }
    }
  }
}
