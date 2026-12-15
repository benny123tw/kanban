import KanbanBindings

/// What an open detail is about.
public enum DetailTarget: Hashable, Sendable {
  case task(String)
}

/// One read of the open detail.
public enum LoadedDetail: Equatable, Sendable {
  case task(TaskDetail)

  var target: DetailTarget {
    switch self {
    case .task(let detail): .task(detail.task.id)
    }
  }
}

extension Board {
  func detail(of target: DetailTarget) throws -> LoadedDetail {
    switch target {
    case .task(let taskID): .task(try taskDetail(taskId: taskID))
    }
  }

  func detail(of target: DetailTarget, at revision: UInt64) throws -> LoadedDetail {
    switch target {
    case .task(let taskID): .task(try taskDetailAt(taskId: taskID, revision: revision))
    }
  }
}
