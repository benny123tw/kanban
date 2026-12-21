import AppKit
import KanbanBindings
import SwiftUI

/// Settings › Issues: the Jira server and the Gitea server.
struct IssuesSettingsView: View {
  @Bindable var settings: SettingsModel
  let issues: IssueServersModel
  /// SwiftUI keeps the views of a closed window, so the pane has to be told whether it shows.
  let onScreen: Bool
  @State private var sheet: SheetRequest?
  @State private var disconnecting: IssueServer?

  private struct SheetRequest: Identifiable {
    let id = UUID()
    let system: IssueSystem
    var address = ""
  }

  var body: some View {
    Form {
      if let error = issues.readError {
        Section {
          Text(error).foregroundStyle(Theme.blockedText).textSelection(.enabled)
        }
      }
      if let servers = issues.servers {
        ForEach(IssueSystem.all, id: \.self) { system in
          Section {
            if let server = servers[system] {
              connected(server)
            } else {
              notConnected(system)
            }
          } header: {
            SettingsHeading(system.name)
          }
        }
      }
      Section {
        Toggle(isOn: $settings.suggestsIssues) {
          Text("Suggest a link from the branch name")
          Text("Looks up keys such as AUTH-123 on the server")
        }
        .id(SettingsRowID.suggestIssues)
      } header: {
        SettingsHeading("Tasks")
      }
      Section {
      } footer: {
        Text(
          "Kanban only reads issues. It never changes anything in Jira or Gitea. While the app is open it checks linked issues every 5 minutes, when you return to it, and on Refresh. For suggestions it also asks the server about the issue keys in branch names, each at most once an hour. Disconnecting deletes the token and keeps the links with their last known values."
        )
        .font(.footnote)
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .formStyle(.grouped)
    .task(id: onScreen) { if onScreen { await issues.paneOpened() } }
    .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
      if onScreen { Task { await issues.check() } }
    }
    .sheet(item: $sheet) { request in
      IssueServerSheet(IssueServerSheetModel(request.system, address: request.address, servers: issues))
    }
    .alert(
      disconnecting.map { "Disconnect \($0.system.name)?" } ?? "",
      isPresented: Binding(get: { disconnecting != nil }, set: { if !$0 { disconnecting = nil } }),
      presenting: disconnecting
    ) { server in
      Button("Cancel", role: .cancel) {}
      Button("Disconnect", role: .destructive) { Task { await issues.disconnect(server.system) } }
    } message: { server in
      Text(
        "Kanban deletes the token for \(server.address.host) from your macOS keychain. The links and their last known values stay."
      )
    }
  }

  private func notConnected(_ system: IssueSystem) -> some View {
    IssueServerRow(system: system, title: "Not connected") {
      Text("Show issues from your \(system.name) server on their tasks").issueServerLine(.secondary)
    } buttons: {
      Button("Connect…") { sheet = SheetRequest(system: system) }
        .accessibilityLabel("Connect \(system.name)…")
    }
  }

  @ViewBuilder private func connected(_ server: IssueServer) -> some View {
    let system = server.system
    IssueServerRow(system: system, title: server.address.host, help: server.address.url) {
      IssueServerState(server: server, check: issues.lastCheck(of: server))
      if let error = issues.disconnectErrors[system] {
        Text(error).issueServerLine(Theme.blockedText)
      }
    } buttons: {
      Button("Change Token…") { sheet = SheetRequest(system: system, address: server.address.url) }
        .accessibilityLabel("Change \(system.name) Token…")
        .disabled(issues.disconnecting.contains(system))
      Button("Disconnect…") { disconnecting = server }
        .accessibilityLabel("Disconnect \(system.name)…")
        .disabled(issues.disconnecting.contains(system))
    }
    if let linked = issues.linkedTasks(system) {
      LabeledContent("Linked tasks") { Text("\(linked)") }
        .id(SettingsRowID.linkedTasks(system))
    }
  }
}

/// The buttons stand beside the title, or below the lines when the title doesn't fit there.
private struct IssueServerRow<Lines: View, Buttons: View>: View {
  let system: IssueSystem
  let title: String
  var help = ""
  @ViewBuilder let lines: Lines
  @ViewBuilder let buttons: Buttons

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 10) {
      Image(systemName: system.symbol)
        .foregroundStyle(.secondary)
        .frame(width: 18)
        .accessibilityHidden(true)
      ViewThatFits(in: .horizontal) {
        VStack(alignment: .leading, spacing: 2) {
          HStack(alignment: .firstTextBaseline, spacing: 10) {
            titleText.frame(maxWidth: .infinity, alignment: .leading)
            buttonRow
          }
          wrappedLines
        }
        VStack(alignment: .leading, spacing: 2) {
          titleText
          wrappedLines
          buttonRow
            .padding(.top, 6)
            .frame(maxWidth: .infinity, alignment: .trailing)
        }
      }
    }
    .id(SettingsRowID.issueServer(system))
  }

  private var titleText: some View {
    Text(title).lineLimit(1).truncationMode(.middle).help(help)
  }

  /// Without an ideal width of their own, the lines leave the choice of the layout to the title.
  private var wrappedLines: some View {
    VStack(alignment: .leading, spacing: 2) { lines }
      .frame(minWidth: 0, idealWidth: 0, maxWidth: .infinity, alignment: .leading)
  }

  private var buttonRow: some View {
    HStack(spacing: 8) { buttons }
      .fixedSize()
  }
}

private struct IssueServerState: View {
  let server: IssueServer
  let check: IssueServersModel.Check?

  var body: some View {
    if let check {
      if let problem = check.problem {
        Text(problem).issueServerLine(Theme.needsYou)
      }
      TimelineView(.everyMinute) { context in
        let now = context.date.ms
        Text(line(check, RelativeTime.ago(check.atMs, now: now)))
          .issueServerLine(.secondary)
          .accessibilityLabel(line(check, RelativeTime.spoken(check.atMs, now: now)))
      }
    } else {
      Text("Checking…").issueServerLine(.secondary)
    }
  }

  private func line(_ check: IssueServersModel.Check, _ age: String) -> String {
    guard check.problem == nil else { return "Checked \(age)" }
    return "\(server.address.isExposed ? "Connected without encryption" : "Connected") · checked \(age)"
  }
}

extension Text {
  fileprivate func issueServerLine(_ color: some ShapeStyle) -> some View {
    font(.subheadline).foregroundStyle(color).fixedSize(horizontal: false, vertical: true)
  }
}
