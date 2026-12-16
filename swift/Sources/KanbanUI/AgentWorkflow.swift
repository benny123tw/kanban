import KanbanBindings
import Observation

/// The instructions that tell agents how to use the board. Paths in the user's home start with `~`, except `kanPath`.
public struct AgentWorkflow: Equatable, Sendable {
  /// `~/.kanban/bin` has this app's `kan` and `kanban-hook`. Another `kan` may not know the commands in the
  /// instructions, or how to remove them.
  public let toolsAreCurrent: Bool
  public let kanPath: String
  public let agents: [AgentInstructions]

  package init(toolsAreCurrent: Bool, kanPath: String, agents: [AgentInstructions]) {
    self.toolsAreCurrent = toolsAreCurrent
    self.kanPath = kanPath
    self.agents = agents
  }
}

extension AgentInstructions {
  var isInstalled: Bool { state == .added || state == .updateAvailable }
  var status: InstructionsStatus { InstructionsStatus(self) }
}

/// What the app calls an agent's instructions.
enum InstructionsStatus: Equatable {
  case notFound, notAdded, added, updateAvailable, edited, notLoaded, needsReview, unreadable
  /// The user added the same text. Kanban can take it over.
  case matches

  init(_ agent: AgentInstructions) {
    if agent.isInstalled, agent.warnings.contains(where: \.notLoaded) {
      self = .notLoaded
      return
    }
    self =
      switch agent.state {
      case .notFound: .notFound
      case .notAdded: .notAdded
      case .added: .added
      case .updateAvailable: .updateAvailable
      case .edited: .edited
      case .conflict: agent.change?.kind == .adopt ? .matches : .needsReview
      case .invalid: .unreadable
      }
  }

  var label: String {
    switch self {
    case .notFound: "Not set up on this Mac"
    case .notAdded: "Not added"
    case .added: "Added"
    case .updateAvailable: "Update available"
    case .edited: "Edited by you"
    case .notLoaded: "Not loaded"
    case .needsReview: "Needs review"
    case .unreadable: "Can’t read"
    case .matches: "Added by you"
    }
  }

  /// Not adding the text, changing it, and waiting with an update are choices, not problems.
  var isProblem: Bool {
    switch self {
    case .notLoaded, .needsReview, .unreadable: true
    case .notFound, .notAdded, .added, .updateAvailable, .edited, .matches: false
    }
  }
}

extension InstructionsChangeKind {
  static func actionTitle(for kinds: Set<Self>) -> String {
    switch kinds {
    case [], [.add]: "Add Instructions"
    case [.update]: "Update Instructions"
    case [.adopt]: "Adopt Instructions"
    default: "Apply Changes"
    }
  }
}

/// Reads and changes the agents' instructions, for the setup guide and for Settings.
@MainActor @Observable
public final class AgentWorkflowModel {
  enum Outcome: Equatable {
    case installed(InstructionsChangeKind, backup: String?)
    /// `kept` says why the text is still in the file.
    case removed(backup: String?, kept: String?)
    case failed(String, backup: String?)
  }

  /// The agents whose files are being changed.
  private(set) var changing: Set<HookAgent> = []
  private(set) var outcomes: [HookAgent: Outcome] = [:]
  public var status: AgentWorkflow? { reading.value }
  public var isBusy: Bool { !changing.isEmpty }

  private let service: any SetupService
  private var reading = LatestReading<AgentWorkflow>()

  init(service: any SetupService) { self.service = service }

  /// Every agent with a change to preview.
  var pending: [AgentInstructions] { status?.agents.filter { $0.change != nil } ?? [] }

  /// The ones whose change Kanban would apply now.
  var changeable: [AgentInstructions] { status?.toolsAreCurrent == true ? pending : [] }

  /// Kanban offers no change until the tools are this app's.
  var waitsForTools: Bool { status?.toolsAreCurrent == false && !pending.isEmpty }

  func read() async {
    let read = reading.start()
    reading.show(await service.agentWorkflow(), from: read)
  }

  /// The agents whose instructions this model added, updated, or adopted.
  var installed: Set<HookAgent> {
    Set(outcomes.filter { if case .installed = $0.value { true } else { false } }.keys)
  }

  var failed: Set<HookAgent> {
    Set(outcomes.filter { if case .failed = $0.value { true } else { false } }.keys)
  }

  func forgetOutcome(of agent: HookAgent) { outcomes[agent] = nil }
  func forgetFailures() { failed.forEach(forgetOutcome) }

  /// Applies the changes as `agents` show them, then reads the files again, so a refused one gets a new preview.
  func apply(_ agents: [AgentInstructions]) async {
    await change(agents.map(\.agent)) {
      for agent in agents {
        guard let change = agent.change else { continue }
        let result = await service.installInstructions(agent.agent, change)
        finish(agent.agent, result, as: .installed(change.kind, backup: result.backupPath))
      }
    }
  }

  func remove(_ agent: HookAgent) async {
    await change([agent]) {
      let result = await service.uninstallInstructions(agent)
      finish(agent, result, as: .removed(backup: result.backupPath, kept: result.kept))
    }
  }

  private func change(_ agents: [HookAgent], _ write: () async -> Void) async {
    guard !isBusy else { return }
    changing = Set(agents)
    defer { changing = [] }
    agents.forEach(forgetOutcome)
    await write()
    await read()
  }

  private func finish(_ agent: HookAgent, _ result: InstructionsResult, as success: Outcome) {
    outcomes[agent] = result.error.map { .failed($0, backup: result.backupPath) } ?? success
  }
}
