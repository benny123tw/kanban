import Foundation
import KanbanBindings

/// The optional rules in docs/install.md that let an agent write to the board without asking. Kanban only shows them.
enum PermissionRules {
  private static let commands = ["claim", "new", "note", "block", "unblock", "done"]

  static func text(for agent: HookAgent, kanPath: String) -> String {
    switch agent {
    case .claude:
      let rules = commands.map { #"      "Bash(kan \#($0) *)""# }.joined(separator: ",\n")
      return """
        {
          "permissions": {
            "allow": [
        \(rules)
            ]
          }
        }
        """
    case .codex:
      let path = kanPath.replacing(#"\"#, with: #"\\"#).replacing(#"""#, with: #"\""#)
      let rules = commands.map { #"prefix_rule(pattern = ["kan", "\#($0)"], decision = "allow")"# }
      return ([#"host_executable(name = "kan", paths = ["\#(path)"])"#] + rules).joined(separator: "\n")
    }
  }

  /// The agent's own settings file, from where its instructions are.
  static func file(for agent: HookAgent, instructions: String) -> String {
    switch agent {
    case .claude: instructions.replacing(/rules\/kanban\.md$/, with: "settings.json")
    case .codex: instructions.replacing(/AGENTS\.md$/, with: "rules/default.rules")
    }
  }
}
