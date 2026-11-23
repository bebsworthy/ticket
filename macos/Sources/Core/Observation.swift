import Foundation

/// How a launchd job's last process ended.
public enum ExitStatus: Sendable, Equatable {
    case neverExited
    case code(Int)
    case signal(String)

    /// Whether launchd starts it again (`KeepAlive: SuccessfulExit false`).
    public var isFailure: Bool {
        switch self {
        case .neverExited: return false
        case .code(let code): return code != 0
        case .signal: return true
        }
    }
}

/// What `launchctl print` says about the agent.
public struct JobInfo: Sendable, Equatable {
    public var pid: Int32?
    public var runs: Int
    public var lastExit: ExitStatus
    public var arguments: [String]

    public init(
        pid: Int32? = nil, runs: Int = 1, lastExit: ExitStatus = .neverExited,
        arguments: [String] = []
    ) {
        self.pid = pid
        self.runs = runs
        self.lastExit = lastExit
        self.arguments = arguments
    }

    /// The `ticket` it runs; behind `/usr/bin/env -u NAME …` when a variable
    /// had to be removed (`LaunchAgent.arguments`).
    public var binaryPath: String? {
        guard arguments.first == LaunchAgent.envPath else { return arguments.first }
        var rest = arguments.dropFirst()
        while rest.first == "-u" { rest = rest.dropFirst(2) }
        return rest.first
    }

    /// The port it serves.
    public var port: Int? {
        guard let flag = arguments.lastIndex(of: "--port"), flag + 1 < arguments.count else {
            return nil
        }
        return Int(arguments[flag + 1])
    }
}

public enum JobObservation: Sendable, Equatable {
    case notLoaded
    case loaded(JobInfo)
    /// `launchctl` did not answer usefully.
    case unknown(String)

    public var info: JobInfo? {
        if case .loaded(let info) = self { return info }
        return nil
    }
}

/// What answered `GET /api/health` on the port.
public enum Probe: Sendable, Equatable {
    case ticket
    /// Something else is listening there.
    case other(String)
    /// Nothing is listening.
    case refused
    /// Something accepts connections and does not answer.
    case silent
}

public enum BinaryObservation: Sendable, Equatable {
    case found(String)
    /// The path that was looked at; `nil` when none is known.
    case missing(String?)

    public var path: String? {
        if case .found(let path) = self { return path }
        return nil
    }
}

/// One look at the world. The reducer derives everything from these.
public struct Observation: Sendable, Equatable {
    public var job: JobObservation
    /// The job's process holds the listening socket of `port`.
    public var jobListens: Bool
    public var probe: Probe
    /// The port that was probed.
    public var port: Int
    /// The port and binary the settings ask for.
    public var wantedPort: Int
    public var binary: BinaryObservation
    /// The process being stopped is still there.
    public var stoppingAlive: Bool
    /// The running job's binary is not the one installed now.
    public var stale: Bool
    /// The last error line of the agent's log, read when the job failed.
    public var logError: String?
    public var now: TimeInterval

    public init(
        job: JobObservation, jobListens: Bool = false, probe: Probe, port: Int,
        wantedPort: Int? = nil, binary: BinaryObservation, stoppingAlive: Bool = false,
        stale: Bool = false, logError: String? = nil, now: TimeInterval
    ) {
        self.job = job
        self.jobListens = jobListens
        self.probe = probe
        self.port = port
        self.wantedPort = wantedPort ?? port
        self.binary = binary
        self.stoppingAlive = stoppingAlive
        self.stale = stale
        self.logError = logError
        self.now = now
    }

    /// `launchctl` and the port, read together.
    enum Facts: Equatable {
        /// Our job serves the port. `answers`: health has the ticket shape.
        case ownUp(JobInfo, pid: Int32, answers: Bool)
        /// Our job's process is alive and not listening yet; the port is free.
        case ownBooting(JobInfo, pid: Int32)
        /// Our job is loaded and someone else has the port.
        case ownBlocked(JobInfo, by: Probe)
        /// Our job's process is gone and launchd will start it (again).
        case ownWaiting(JobInfo)
        /// Our job is loaded and done: it exited cleanly.
        case ownIdle(JobInfo)
        /// Nothing of ours; a `ticket serve` started elsewhere has the port.
        case foreign
        /// Nothing of ours; something else has the port.
        case taken(String)
        /// Nothing of ours; something has the port and does not answer.
        case takenSilent
        /// Nothing of ours, port free.
        case free
        /// `launchctl` could not tell.
        case blind(String)
    }

    var facts: Facts {
        switch job {
        case .unknown(let why): return .blind(why)
        case .notLoaded:
            switch probe {
            case .ticket: return .foreign
            case .other(let what): return .taken(what)
            case .silent: return .takenSilent
            case .refused: return .free
            }
        case .loaded(let info):
            if let pid = info.pid {
                if jobListens { return .ownUp(info, pid: pid, answers: probe == .ticket) }
                return probe == .refused ? .ownBooting(info, pid: pid) : .ownBlocked(info, by: probe)
            }
            if info.lastExit == .code(0) {
                // Done and at rest: whoever has the port is not disturbed by it.
                return probe == .refused ? .ownIdle(info) : .ownBlocked(info, by: probe)
            }
            return probe == .refused ? .ownWaiting(info) : .ownBlocked(info, by: probe)
        }
    }
}
