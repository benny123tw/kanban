import SwiftUI

struct SnapshotView: View {
  let arguments: ArraySlice<String>
  @State private var snapshot: Result<SnapshotSummary, any Error>?

  var body: some View {
    Group {
      switch snapshot {
      case .none:
        ProgressView("Reading Kanban logs…")
      case .success(let summary):
        VStack(alignment: .leading, spacing: 14) {
          LabeledContent("Tasks", value: summary.taskCount.formatted())
          LabeledContent("Unassigned sessions", value: summary.unassignedSessionCount.formatted())
          Divider()
          Text("Data directory")
            .foregroundStyle(.secondary)
          Text(summary.dataDirectory)
            .font(.callout.monospaced())
            .textSelection(.enabled)
        }
      case .failure(let error):
        ContentUnavailableView(
          "Couldn’t read Kanban logs",
          systemImage: "exclamationmark.triangle",
          description: Text(error.localizedDescription)
        )
      }
    }
    .padding(24)
    .frame(minWidth: 420, idealWidth: 500, minHeight: 180)
    .task {
      let result = await Task.detached(priority: .userInitiated) { [arguments] in
        Result {
          let dataDirectory = try LaunchMode.window.dataDirectory(from: arguments)
          return try SnapshotSummary.read(dataDirectory: dataDirectory)
        }
      }.value
      if !Task.isCancelled {
        snapshot = result
      }
    }
  }
}
