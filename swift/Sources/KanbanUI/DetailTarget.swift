import KanbanBindings

/// What an open detail is about. A session is named by its key.
public enum DetailTarget: Hashable, Sendable {
  case task(String)
  case session(String)

  /// "KAN-5" or "Claude 7f3a"
  var name: String {
    switch self {
    case .task(let taskID): taskID
    case .session(let key): DetailProjection.sessionName(key)
    }
  }
}

/// One read of the open detail.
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
