import Foundation

/// The six states of the status icon. The `rawValue` names the bundled SVG;
/// `needsYou` is `running` with the count beside it.
public enum StatusIcon: String, Sendable, CaseIterable {
    case running = "menubar-running"
    case stale = "menubar-stale"
    case busy = "menubar-busy"
    case stopped = "menubar-stopped"
    case failed = "menubar-failed"
}

/// What the status item shows: icon, count, tooltip and what VoiceOver says.
public struct StatusAppearance: Sendable, Equatable {
    public var icon: StatusIcon
    /// The number beside the icon; `nil` when there is nothing to decide, or
    /// the app cannot know.
    public var badge: String?
    public var tooltip: String
    public var accessibilityLabel: String

    public init(_ snapshot: Snapshot) {
        let toDecide = snapshot.inbox.value?.toDecide ?? 0
        let questions = toDecide == 1 ? "1 question to decide" : "\(toDecide) questions to decide"
        switch snapshot.state {
        case .running(let running):
            icon = running.stale ? .stale : .running
            badge = toDecide == 0 ? nil : toDecide > 99 ? "99+" : String(toDecide)
            var parts = [running.answers ? "running" : "running, not answering"]
            if running.owner == .foreign { parts[0] += ", started elsewhere" }
            if running.stale { parts.append("newer version installed") }
            if toDecide > 0 { parts.append(questions) }
            tooltip = "Ticket: " + parts.joined(separator: " · ")
            accessibilityLabel = "Ticket server " + parts.joined(separator: ", ")
        case .starting(let recovering):
            icon = .busy
            let what = recovering ? "restarting after a crash" : "starting"
            tooltip = "Ticket: \(what)"
            accessibilityLabel = "Ticket server \(what)"
        case .stopping(let restarting):
            icon = .busy
            let what = restarting ? "restarting" : "stopping"
            tooltip = "Ticket: \(what)"
            accessibilityLabel = "Ticket server \(what)"
        case .unknown:
            icon = .busy
            tooltip = "Ticket: checking"
            accessibilityLabel = "Ticket server, checking"
        case .stopped:
            icon = .stopped
            tooltip = "Ticket: stopped"
            accessibilityLabel = "Ticket server stopped"
        case .failed(let failure):
            icon = .failed
            tooltip = "Ticket: failed · \(failure.reason)"
            accessibilityLabel = "Ticket server failed. \(failure.reason)"
        }
    }
}
