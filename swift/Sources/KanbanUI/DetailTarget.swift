import KanbanBindings

public enum DetailTarget: Hashable, Sendable {
  case task(String)
  case session(String)

  var name: String {
    switch self {
    case .task(let taskID): taskID
    case .session(let key): DetailProjection.sessionName(key)
    }
  }
}

public enum LoadedDetail: Equatable, Sendable {
  case task(TaskDetail)
  case session(SessionDetail)

  var target: DetailTarget {
    switch self {
    case .task(let detail): .task(detail.task.id)
    case .session(let detail): .session(detail.session.key)
    }
  }

  var unseen: [SeenMark] {
    switch self {
    case .task(let detail): detail.unseen
    case .session(let detail): detail.unseen
    }
  }

  var taskDetail: TaskDetail? {
    if case .task(let detail) = self { detail } else { nil }
  }

  var sessionDetail: SessionDetail? {
    if case .session(let detail) = self { detail } else { nil }
  }

  /// A page shows a detail at the later of the detail's `nowMs` and the model's, so two reads that differ only in
  /// times no later than the model's show the same.
  func showsSame(as other: LoadedDetail, at modelNowMs: UInt64) -> Bool {
    max(nowMs, other.nowMs) <= modelNowMs && retimed(other.nowMs) == other
  }

  private var nowMs: UInt64 {
    switch self {
    case .task(let detail): detail.nowMs
    case .session(let detail): detail.nowMs
    }
  }

  private func retimed(_ nowMs: UInt64) -> LoadedDetail {
    switch self {
    case .task(var detail):
      detail.nowMs = nowMs
      return .task(detail)
    case .session(var detail):
      detail.nowMs = nowMs
      return .session(detail)
    }
  }
}

extension SessionDetail {
  var place: SessionPlace {
    session.taskId.map(SessionPlace.task) ?? (dismissed ? .dismissed : .unassigned)
  }
}

extension Board {
  func detail(of target: DetailTarget) throws -> LoadedDetail {
    switch target {
    case .task(let taskID): .task(try taskDetail(taskId: taskID))
    case .session(let key): .session(try sessionDetail(sessionKey: key))
    }
  }

  func detail(of target: DetailTarget, at revision: UInt64) throws -> LoadedDetail {
    switch target {
    case .task(let taskID): .task(try taskDetailAt(taskId: taskID, revision: revision))
    case .session(let key): .session(try sessionDetailAt(sessionKey: key, revision: revision))
    }
  }
}
