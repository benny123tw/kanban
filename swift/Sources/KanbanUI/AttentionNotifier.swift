import KanbanBindings

@MainActor
public protocol NotificationSink {
  func deliveredIDs() async -> Set<String>
  func post(_ notification: BoardNotification)
  func withdraw(_ ids: Set<String>)
  /// Makes the reminders that macOS keeps match `reminders`, and returns whether macOS can show them.
  func schedule(_ reminders: [BoardReminder]) async -> NotificationAuthorization
}

@MainActor
final class AttentionNotifier {
  private let sink: any NotificationSink
  private var known: Set<String> = []
  private var eligible: Set<String>?

  init(sink: any NotificationSink) {
    self.sink = sink
    Task { [weak self] in
      let delivered = await sink.deliveredIDs()
      self?.restoreDelivered(delivered)
    }
  }

  func post(_ notification: BoardNotification) {
    known.insert(notification.id)
    sink.post(notification)
  }

  func reconcile(eligibleIDs: [String]) {
    let eligible = Set(eligibleIDs)
    self.eligible = eligible
    withdrawCleared(eligible: eligible)
  }

  private func restoreDelivered(_ delivered: Set<String>) {
    known.formUnion(delivered)
    // The system lookup can finish after the first snapshot.
    if let eligible { withdrawCleared(eligible: eligible) }
  }

  private func withdrawCleared(eligible: Set<String>) {
    let cleared = known.subtracting(eligible)
    guard !cleared.isEmpty else { return }
    known.subtract(cleared)
    sink.withdraw(cleared)
  }
}
