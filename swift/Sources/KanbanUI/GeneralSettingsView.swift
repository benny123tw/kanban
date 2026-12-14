import AppKit
import SwiftUI

struct GeneralSettingsView: View {
  @Bindable var settings: SettingsModel
  let updateStatus: UpdateStatus?

  var body: some View {
    Form {
      Section {
        UpdateRow(status: updateStatus).id(SettingsRowID.updates)
      }
      Section {
        AppearancePicker(selection: $settings.appearance).id(SettingsRowID.appearance)
      } header: {
        SettingsHeading("Appearance")
      }
      Section {
        LabeledContent {
          if settings.notifications == .notDetermined {
            Button("Turn On…") { Task { await settings.turnOnNotifications() } }
              .disabled(settings.requestingNotifications)
          } else {
            Button("Open System Settings…") { settings.openNotificationSettings() }
          }
        } label: {
          Text("Notify when a session needs you")
          Text(Self.notificationLine(settings.notifications))
        }
        .id(SettingsRowID.notifications)
      } header: {
        SettingsHeading("Notifications")
      }
      Section {
        Picker(selection: $settings.autoArchive) {
          ForEach(AutoArchive.allCases, id: \.self) { Text($0.title).tag($0) }
        } label: {
          Text("Archive done tasks")
          Text(settings.autoArchive.explanation)
        }
        .id(SettingsRowID.autoArchive)
      } header: {
        SettingsHeading("Tasks")
      }
      Section {
        LabeledContent {
          Button("Show in Finder") { settings.revealDataDirectory() }
            .disabled(settings.report?.dataDirExists != true)
        } label: {
          Text("Data folder")
          Text(DetailProjection.abbreviatingHome(settings.dataDirectory))
            .font(.system(.subheadline, design: .monospaced))
            .lineLimit(1)
            .truncationMode(.middle)
            .textSelection(.enabled)
            .help(settings.dataDirectory)
        }
        .id(SettingsRowID.dataFolder)
        LabeledContent {
          if let bytes = settings.eventLogBytes {
            Text(Self.eventLogSize(bytes))
          }
        } label: {
          Text("Event log")
          Text("Older events are compacted and kept for 30 days.")
        }
        .id(SettingsRowID.eventLog)
      } header: {
        SettingsHeading("Data")
      }
    }
    .formStyle(.grouped)
  }

  static func notificationLine(_ authorization: NotificationAuthorization?) -> String {
    switch authorization {
    case .on: "On"
    case .off: "Turned off in System Settings, so Kanban can’t post."
    case .notDetermined: "Not asked yet"
    case nil: "Checking…"
    }
  }

  /// ByteCountFormatter writes zero as “Zero KB”.
  static func eventLogSize(_ bytes: UInt64) -> String {
    bytes == 0 ? "None" : ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
  }
}

private struct UpdateRow: View {
  let status: UpdateStatus?

  var body: some View {
    HStack(spacing: 12) {
      AppIcon(size: 40)
      VStack(alignment: .leading, spacing: 2) {
        Text(title).font(.headline)
        if let checked = status?.lastCheck?.date {
          TimelineView(.everyMinute) { context in
            Text("Last checked \(RelativeTime.ago(Self.ms(checked), now: Self.ms(context.date)))")
              .font(.subheadline)
              .foregroundStyle(.secondary)
              .accessibilityLabel(
                "Last checked \(RelativeTime.spoken(Self.ms(checked), now: Self.ms(context.date)))")
          }
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      if let status {
        Button(status.actionTitle, action: status.check)
          .disabled(!status.canCheck)
      }
    }
    .padding(.vertical, 4)
  }

  private var title: String {
    let info = Bundle.main.infoDictionary
    let name = info?["CFBundleName"] as? String ?? "Kanban"
    let version = (info?["CFBundleShortVersionString"] as? String).map { "\(name) \($0)" } ?? name
    guard let status else { return version }
    if let available = status.availableVersion { return "Kanban \(available) is available" }
    return status.lastCheck?.upToDate == true ? "\(version) is up to date" : version
  }

  private static func ms(_ date: Date) -> UInt64 {
    UInt64(max(date.timeIntervalSince1970, 0) * 1_000)
  }
}

private struct AppearancePicker: View {
  @Binding var selection: AppAppearance

  var body: some View {
    HStack(spacing: 18) {
      ForEach(AppAppearance.allCases, id: \.self) { appearance in
        let selected = appearance == selection
        Button {
          selection = appearance
        } label: {
          VStack(spacing: 6) {
            AppearanceThumbnail(appearance: appearance)
              .padding(3)
              .overlay {
                RoundedRectangle(cornerRadius: 9)
                  .strokeBorder(
                    selected ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.separator),
                    lineWidth: selected ? 2.5 : 1)
              }
            Text(appearance.title)
              .font(.subheadline)
              .fontWeight(selected ? .semibold : .regular)
          }
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(appearance.title)
        .accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(.vertical, 4)
    .accessibilityElement(children: .contain)
    .accessibilityLabel("Appearance")
  }
}

private struct AppearanceThumbnail: View {
  let appearance: AppAppearance

  var body: some View {
    Group {
      switch appearance {
      case .light: WindowSketch(dark: false)
      case .dark: WindowSketch(dark: true)
      case .system:
        WindowSketch(dark: false).overlay {
          WindowSketch(dark: true).mask(alignment: .trailing) {
            Rectangle().frame(width: 40)
          }
        }
      }
    }
    .frame(width: 80, height: 50)
    .clipShape(RoundedRectangle(cornerRadius: 6))
  }
}

/// The thumbnails show each appearance whatever the current one is, so their colors are fixed.
private struct WindowSketch: View {
  let dark: Bool

  var body: some View {
    let line = dark ? Color.white : Color.black
    HStack(spacing: 6) {
      RoundedRectangle(cornerRadius: 3)
        .fill(line.opacity(dark ? 0.10 : 0.07))
        .frame(width: 20)
        .padding([.vertical, .leading], 4)
      VStack(alignment: .leading, spacing: 4) {
        Capsule().fill(line.opacity(dark ? 0.25 : 0.15)).frame(width: 30, height: 5)
        Capsule().fill(line.opacity(dark ? 0.25 : 0.15)).frame(width: 22, height: 5)
        Spacer(minLength: 0)
      }
      .padding(.top, 8)
      Spacer(minLength: 0)
    }
    .background(dark ? Color(red: 0.165, green: 0.169, blue: 0.188) : Color(red: 0.953, green: 0.953, blue: 0.961))
  }
}
