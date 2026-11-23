import Foundation

/// Whose server answers.
public enum Owner: Sendable, Equatable {
    /// The launchd agent of this app.
    case own(pid: Int32)
    /// A `ticket serve` started by hand: used, never stopped.
    case foreign
}

public struct Running: Sendable, Equatable {
    public var owner: Owner
    public var port: Int
    /// `false`: the port is held but health does not answer.
    public var answers: Bool
    /// A newer binary is installed than the one running (own servers only).
    public var stale: Bool
    /// The settings ask for another port or binary than it runs with.
    public var settingsChanged: Bool

    public init(
        owner: Owner, port: Int, answers: Bool = true, stale: Bool = false,
        settingsChanged: Bool = false
    ) {
        self.owner = owner
        self.port = port
        self.answers = answers
        self.stale = stale
        self.settingsChanged = settingsChanged
    }

    public var isOwn: Bool { owner != .foreign }
}

public enum Failure: Sendable, Equatable {
    /// Something that is not `ticket` has the port.
    case portInUse(port: Int)
    /// No `ticket` at the configured path (`nil`: none was found).
    case binaryMissing(String?)
    /// The server exited; the log's last error, when it has one.
    case crashed(exit: ExitStatus, log: String?, loop: Bool)
    /// launchd refused to start it.
    case startFailed(String)
    /// It is still there after being told to stop.
    case stopFailed(String)

    /// Conditions of the world, gone when the world changes. The others
    /// stand until the human acts or a server is up.
    var isCondition: Bool {
        switch self {
        case .portInUse, .binaryMissing: return true
        case .crashed, .startFailed, .stopFailed: return false
        }
    }

    public var reason: String {
        switch self {
        case .portInUse(let port): return "Port \(port) is in use by another program"
        case .binaryMissing(nil): return "ticket was not found: choose it in Settings"
        case .binaryMissing(let path?): return "No ticket program at \(path)"
        case .crashed(let exit, let log, let loop):
            let what = loop ? "The server kept exiting" : "The server exited"
            if let log { return "\(what): \(log)" }
            switch exit {
            case .code(78): return "\(what): launchd could not run it"
            case .code(let code): return "\(what) with code \(code)"
            case .signal(let signal): return "\(what) (\(signal))"
            case .neverExited: return what
            }
        case .startFailed(let message): return "The server could not be started: \(message)"
        case .stopFailed(let message): return "The server could not be stopped: \(message)"
        }
    }
}

public enum ServerState: Sendable, Equatable {
    /// Nothing observed yet.
    case unknown
    case stopped
    /// `recovering`: launchd is starting it again after a crash.
    case starting(recovering: Bool)
    case running(Running)
    case stopping(restarting: Bool)
    case failed(Failure)

    public var running: Running? {
        if case .running(let running) = self { return running }
        return nil
    }
}
