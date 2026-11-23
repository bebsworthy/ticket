import Foundation

/// What is known of the questions. Only while a server is up.
public enum InboxState: Sendable, Equatable {
    case unknown
    /// `problem`: the last refresh failed and the data is from before.
    case known(Inbox, problem: String?)
    /// Never read, and why.
    case unavailable(String)
    /// The server has no such route.
    case unsupported

    public var value: Inbox? {
        if case .known(let inbox, _) = self { return inbox }
        return nil
    }

    /// Good data survives a bad answer.
    public func receiving(_ answer: InboxAnswer) -> InboxState {
        switch answer {
        case .inbox(let inbox): return .known(inbox, problem: nil)
        case .unsupported: return .unsupported
        case .failed(let problem):
            if case .known(let inbox, _) = self { return .known(inbox, problem: problem) }
            return .unavailable(problem)
        }
    }
}

/// Everything the UI shows.
public struct Snapshot: Sendable, Equatable {
    public var state: ServerState
    public var inbox: InboxState
    /// "Start the server at login", as it is on disk.
    public var startsAtLogin: Bool
    public var binary: BinaryObservation

    public init(
        state: ServerState = .unknown, inbox: InboxState = .unknown, startsAtLogin: Bool = false,
        binary: BinaryObservation = .missing(nil)
    ) {
        self.state = state
        self.inbox = inbox
        self.startsAtLogin = startsAtLogin
        self.binary = binary
    }
}
