import KanbanBindings
import Synchronization

enum LiveEvent: Sendable {
  case change(revision: UInt64, snapshot: BoardSnapshot)
  case notification(BoardNotification)
  case issue(BoardIssue)
}

/// Rust calls this on its worker thread. It only enqueues, so the worker never waits on the main
/// actor and never reenters the board while it holds the worker's state.
final class LiveObserver: BoardObserver {
  private let continuation: AsyncStream<LiveEvent>.Continuation

  init(_ continuation: AsyncStream<LiveEvent>.Continuation) {
    self.continuation = continuation
  }

  func onChange(revision: UInt64, snapshot: BoardSnapshot) throws {
    continuation.yield(.change(revision: revision, snapshot: snapshot))
  }

  func onNotification(notification: BoardNotification) throws {
    continuation.yield(.notification(notification))
  }

  func onError(issue: BoardIssue) throws {
    continuation.yield(.issue(issue))
  }
}

/// One `Board.start` subscription. The consumer refers to it only by `id`, so neither keeps the
/// other alive.
final class LiveSession: Sendable {
  let id: Int
  let observer: LiveObserver
  let consumer: Task<Void, Never>
  let start: Task<Result<Void, any Error>, Never>
  private let continuation: AsyncStream<LiveEvent>.Continuation

  init(
    id: Int, continuation: AsyncStream<LiveEvent>.Continuation, observer: LiveObserver,
    consumer: Task<Void, Never>, start: Task<Result<Void, any Error>, Never>
  ) {
    self.id = id
    self.continuation = continuation
    self.observer = observer
    self.consumer = consumer
    self.start = start
  }

  func close() {
    continuation.finish()
    consumer.cancel()
  }
}

/// The current session and clock, reachable from the model's nonisolated deinit so a released
/// model still ends its stream and tasks.
final class LiveLifetime: Sendable {
  private struct State {
    var session: LiveSession?
    var clock: Task<Void, Never>?
  }
  private let state = Mutex(State())

  func begin(_ session: LiveSession, clock: Task<Void, Never>) {
    let previous = state.withLock { state in
      defer { state = State(session: session, clock: clock) }
      return state
    }
    previous.session?.close()
    previous.clock?.cancel()
  }

  func end() {
    let previous = state.withLock { state in
      defer { state = State() }
      return state
    }
    previous.session?.close()
    previous.clock?.cancel()
  }
}

struct DetailKey: Equatable, Sendable {
  let target: DetailTarget
  let revision: UInt64
}
