import Foundation

/// The server state machine: a pure reducer over observations, finished
/// `launchctl` calls and what the human asked for. It owns no clock and does
/// no I/O; the engine performs the effects it returns, in order.
///
/// - A foreign server is never stopped: the only effects are a bootstrap and
///   a bootout of our own label.
/// - Opening the app starts nothing: only `.start` and `.restart` lead to a
///   bootstrap.
/// - Waiting ends on an observation. Elapsed time only bounds how long a stop
///   may go without one.
public struct Machine: Sendable {
    public enum Effect: Sendable, Equatable {
        case bootstrap
        case bootout
    }

    public enum Event: Sendable {
        /// `epoch`: the machine's epoch when the look began. A look that began
        /// before the last command or effect is ignored.
        case observed(Observation, epoch: Int)
        case start
        case stop
        case restart
        case settingsChanged
        /// `error`: launchctl's message, `nil` when the agent is loaded.
        case bootstrapped(error: String?)
        /// `error`: launchctl's message, `nil` when done or already so.
        case bootedOut(error: String?)
    }

    private enum AfterStop: Equatable {
        /// Whatever is then observed.
        case settle
        case start
        case fail(Failure)
    }

    private enum Operation: Equatable {
        /// Look at the port and the binary before starting.
        case preflight
        /// The agent was bootstrapped; not up yet.
        case launching
        case stopping(StopProgress)
    }

    private struct StopProgress: Equatable {
        var after: AfterStop
        var since: TimeInterval?
        var bootouts = 1
        var error: String?
    }

    /// Observations that must agree before something surprising is believed.
    static let confirmations = 2
    /// Health misses before a server that holds its port reads as not answering.
    static let silentLimit = 3
    /// Failed launches in a row, none of which served, that end a crash loop.
    static let failedLaunchLimit = 3
    /// Crashes of a server that had served, within `crashWindow`, that do.
    static let crashLimit = 5
    static let crashWindow: TimeInterval = 300
    /// When a bootout that changed nothing is repeated.
    static let bootoutRetry: TimeInterval = 10
    static let bootoutLimit = 3

    public private(set) var state: ServerState = .unknown
    public private(set) var epoch = 0
    /// The process a stop waits for; the engine reports `stoppingAlive` on it.
    public private(set) var stoppingPid: Int32?
    private var operation: Operation?
    /// The last process seen of our job.
    private var ownPid: Int32?

    private var silentStreak = 0
    private var blockedStreak = 0
    private var surpriseStreak = 0
    private var blindStreak = 0

    /// The runs count the next launch failures are counted from.
    private var baseRuns: Int?
    private var servedRuns: Int?
    private var crashes: [TimeInterval] = []

    public init() {}

    /// Something is about to change: look again soon.
    public var isUnsettled: Bool {
        if operation != nil { return true }
        switch state {
        case .unknown, .starting, .stopping: return true
        default:
            return blockedStreak > 0 || surpriseStreak > 0
                || (1..<Self.silentLimit).contains(silentStreak)
                || (1..<Self.silentLimit).contains(blindStreak)
        }
    }

    public mutating func handle(_ event: Event) -> [Effect] {
        switch event {
        case .observed(let observation, let epoch):
            guard epoch == self.epoch else { return [] }
            return observed(observation)
        case .start:
            switch state {
            case .stopped, .failed, .unknown:
                begin(.preflight)
                state = .starting(recovering: false)
            default: break
            }
            return []
        case .stop:
            switch state {
            case .running(let running) where running.isOwn: return stop(then: .settle)
            case .starting, .failed(.stopFailed): return stop(then: .settle)
            case .stopping(restarting: true): return stop(then: .settle)
            default: return []
            }
        case .restart:
            switch state {
            case .running(let running) where running.isOwn: return stop(then: .start)
            default: return []
            }
        case .settingsChanged:
            epoch += 1
            resetStreaks()
            return []
        case .bootstrapped(let error):
            epoch += 1
            guard operation == .launching, let error else { return [] }
            operation = nil
            state = .failed(.startFailed(error))
            return []
        case .bootedOut(let error):
            epoch += 1
            if case .stopping(var progress) = operation {
                progress.error = error
                operation = .stopping(progress)
            }
            return []
        }
    }

    // MARK: - Operations

    private mutating func begin(_ operation: Operation?) {
        self.operation = operation
        epoch += 1
        resetStreaks()
    }

    private mutating func resetStreaks() {
        silentStreak = 0
        blockedStreak = 0
        surpriseStreak = 0
        blindStreak = 0
    }

    private mutating func stop(then after: AfterStop) -> [Effect] {
        stoppingPid = ownPid ?? stoppingPid
        begin(.stopping(StopProgress(after: after)))
        state = .stopping(restarting: after == .start)
        return [.bootout]
    }

    private mutating func observed(_ look: Observation) -> [Effect] {
        let facts = look.facts
        if case .blind = facts { blindStreak += 1 } else { blindStreak = 0 }
        switch facts {
        case .takenSilent, .ownUp(_, _, answers: false), .ownBlocked(_, by: .silent): break
        default: silentStreak = 0
        }
        switch facts {
        case .ownBlocked: break
        default: blockedStreak = 0
        }
        account(facts, look)
        let surprises = surpriseStreak
        defer { if surpriseStreak == surprises { surpriseStreak = 0 } }
        switch operation {
        case .preflight: return preflight(facts, look)
        case .launching: return launching(facts, look)
        case .stopping(let progress): return stopping(progress, facts, look)
        case nil: return settle(facts, look)
        }
    }

    private mutating func preflight(_ facts: Observation.Facts, _ look: Observation) -> [Effect] {
        switch facts {
        case .ownUp, .ownBooting:
            begin(nil)
            return settle(facts, look)
        case .ownWaiting, .ownIdle, .ownBlocked:
            // Loaded from an older start: unload it, then look again.
            return stop(then: .start)
        case .foreign:
            begin(nil)
            return settle(facts, look)
        case .taken, .takenSilent:
            begin(nil)
            state = .failed(.portInUse(port: look.port))
            return []
        case .blind(let why):
            guard blindStreak >= Self.silentLimit else { return [] }
            begin(nil)
            state = .failed(.startFailed(why))
            return []
        case .free:
            guard case .found = look.binary else {
                begin(nil)
                state = .failed(.binaryMissing(missingPath(look)))
                return []
            }
            begin(.launching)
            forgetRuns()
            state = .starting(recovering: false)
            return [.bootstrap]
        }
    }

    private mutating func launching(_ facts: Observation.Facts, _ look: Observation) -> [Effect] {
        switch facts {
        case .ownUp(_, _, let answers):
            if !answers {
                silentStreak += 1
                guard silentStreak >= Self.silentLimit else { return [] }
            }
            operation = nil
            return settle(facts, look)
        case .ownBooting, .blind: return []
        case .ownWaiting(let info):
            guard info.lastExit.isFailure else { return [] }
            return stop(then: .fail(crash(info, look, loop: false)))
        case .ownBlocked:
            return blocked()
        case .ownIdle, .foreign, .taken, .takenSilent, .free:
            operation = nil
            return settle(facts, look)
        }
    }

    private mutating func stopping(
        _ progress: StopProgress, _ facts: Observation.Facts, _ look: Observation
    ) -> [Effect] {
        var progress = progress
        let since = progress.since ?? look.now
        progress.since = since
        operation = .stopping(progress)

        switch facts {
        case .foreign, .taken, .takenSilent, .free:
            if look.stoppingAlive {
                guard look.now - since > Self.bootoutRetry * Double(Self.bootoutLimit) else { return [] }
                return give(up: "its process is still running")
            }
            return stopped(progress.after, facts, look)
        case .blind(let why):
            guard look.now - since > Self.bootoutRetry * Double(Self.bootoutLimit) else { return [] }
            return give(up: why)
        case .ownUp(let info, _, _), .ownBooting(let info, _), .ownBlocked(let info, _),
            .ownWaiting(let info), .ownIdle(let info):
            if let pid = info.pid { stoppingPid = pid }
            guard look.now - since > Self.bootoutRetry else { return [] }
            guard progress.bootouts < Self.bootoutLimit else {
                return give(up: progress.error ?? "launchd still has it loaded")
            }
            progress.bootouts += 1
            progress.since = look.now
            operation = .stopping(progress)
            epoch += 1
            return [.bootout]
        }
    }

    private mutating func stopped(
        _ after: AfterStop, _ facts: Observation.Facts, _ look: Observation
    ) -> [Effect] {
        stoppingPid = nil
        state = .stopped
        switch after {
        case .settle:
            begin(nil)
            return settle(facts, look)
        case .start:
            begin(.preflight)
            state = .starting(recovering: false)
            return []
        case .fail(let failure):
            begin(nil)
            state = .failed(failure)
            return settle(facts, look)
        }
    }

    private mutating func give(up message: String) -> [Effect] {
        begin(nil)
        stoppingPid = nil
        state = .failed(.stopFailed(message))
        return []
    }

    /// Our job is loaded and someone else has the port: unload it, so launchd
    /// does not retry for ever, then show who has the port.
    private mutating func blocked() -> [Effect] {
        blockedStreak += 1
        guard blockedStreak >= Self.confirmations else { return [] }
        return stop(then: .settle)
    }

    // MARK: - At rest

    private mutating func settle(_ facts: Observation.Facts, _ look: Observation) -> [Effect] {
        switch facts {
        case .ownUp(let info, let pid, let answers):
            ownUp(info, pid, answers, look)
        case .ownBooting(let info, let pid):
            // A server that answered a moment ago and is closing its port.
            if state.running?.owner == .own(pid: pid), surprised() { break }
            return recover(info, look)
        case .ownWaiting(let info):
            return recover(info, look)
        case .ownBlocked(let info, let by):
            // Loaded and done: launchd will not start it, so nothing blocks.
            if info.pid == nil, info.lastExit == .code(0) {
                occupied(by, look)
                break
            }
            switch state {
            case .unknown, .stopped, .starting: state = .starting(recovering: isRecovering)
            default: break
            }
            return blocked()
        case .ownIdle:
            if !keepsFailure { state = .stopped }
        case .foreign:
            occupied(.ticket, look)
        case .taken(let what):
            occupied(.other(what), look)
        case .takenSilent:
            occupied(.silent, look)
        case .free:
            free(look)
        case .blind:
            blind(look)
        }
        return []
    }

    private mutating func free(_ look: Observation) {
        if keepsFailure { return }
        if case .missing(let path) = look.binary {
            // Confirmed, because an install replaces the file.
            if case .failed(.binaryMissing) = state {
                state = .failed(.binaryMissing(path))
                return
            }
            if !surprised() {
                state = .failed(.binaryMissing(path))
                return
            }
        }
        state = .stopped
    }

    private mutating func ownUp(
        _ info: JobInfo, _ pid: Int32, _ answers: Bool, _ look: Observation
    ) {
        if !answers { silentStreak += 1 }
        let before = state.running
        let same = before?.owner == .own(pid: pid)
        if !answers, !same, silentStreak < Self.silentLimit {
            // Listening and not answering yet: still on its way up.
            state = .starting(recovering: isRecovering)
            return
        }
        let wanted = look.binary.path
        let changed =
            look.wantedPort != look.port || (wanted != nil && info.binaryPath != wanted)
        state = .running(
            Running(
                owner: .own(pid: pid), port: look.port,
                answers: answers || (same && before?.answers == true && silentStreak < Self.silentLimit),
                stale: look.stale, settingsChanged: changed))
    }

    /// launchd is starting the job by itself: at login, or after a crash.
    private mutating func recover(_ info: JobInfo, _ look: Observation) -> [Effect] {
        if loops(info, look) {
            return stop(then: .fail(crash(info, look, loop: true)))
        }
        if info.lastExit == .code(78), case .missing(let path) = look.binary, info.binaryPath == path {
            return stop(then: .settle)
        }
        state = .starting(recovering: info.lastExit.isFailure)
        return []
    }

    /// Nothing of ours runs and the port is held.
    private mutating func occupied(_ by: Probe, _ look: Observation) {
        let before = state.running
        switch by {
        case .ticket:
            state = .running(Running(owner: .foreign, port: look.port))
        case .other:
            // One odd answer from a known server is not a port conflict.
            if before != nil, surprised() { return }
            if !keepsFailure { state = .failed(.portInUse(port: look.port)) }
        case .silent:
            silentStreak += 1
            if let before, before.owner == .foreign, before.port == look.port {
                if silentStreak >= Self.silentLimit {
                    state = .running(Running(owner: .foreign, port: look.port, answers: false))
                }
                return
            }
            if silentStreak >= Self.confirmations, !keepsFailure {
                state = .failed(.portInUse(port: look.port))
            }
        case .refused: break
        }
    }

    /// `launchctl` cannot say. What is known is kept unless the port itself
    /// contradicts it, and a server that answers is not claimed as ours.
    private mutating func blind(_ look: Observation) {
        guard blindStreak >= (state == .unknown ? Self.confirmations : Self.silentLimit),
            !keepsFailure
        else { return }
        switch look.probe {
        case .ticket:
            if state.running == nil { state = .running(Running(owner: .foreign, port: look.port)) }
        case .refused: state = .stopped
        case .other, .silent:
            if state.running == nil { state = .failed(.portInUse(port: look.port)) }
        }
    }

    // MARK: - Helpers

    private var keepsFailure: Bool {
        if case .failed(let failure) = state { return !failure.isCondition }
        return false
    }

    private var isRecovering: Bool {
        if case .starting(let recovering) = state { return recovering }
        return false
    }

    /// Counts a surprising look; `true` while it is not yet believed.
    private mutating func surprised() -> Bool {
        surpriseStreak += 1
        return surpriseStreak < Self.confirmations
    }

    private func missingPath(_ look: Observation) -> String? {
        if case .missing(let path) = look.binary { return path }
        return nil
    }

    private func crash(_ info: JobInfo, _ look: Observation, loop: Bool) -> Failure {
        if info.lastExit == .code(78), case .missing(let path) = look.binary {
            return .binaryMissing(path)
        }
        return .crashed(exit: info.lastExit, log: look.logError, loop: loop)
    }

    /// Nothing is loaded, or it was loaded afresh.
    private mutating func forgetRuns() {
        baseRuns = nil
        servedRuns = nil
        ownPid = nil
        crashes = []
    }

    /// Crash bookkeeping. launchd's `runs` counts launches, so launches
    /// between two looks are not missed.
    private mutating func account(_ facts: Observation.Facts, _ look: Observation) {
        guard let info = look.job.info else {
            if look.job == .notLoaded { forgetRuns() }
            return
        }
        if let pid = info.pid { ownPid = pid }
        if let base = baseRuns, info.runs < base { forgetRuns() }
        if case .ownUp(_, _, true) = facts {
            if let served = servedRuns, info.runs > served { crashes.append(look.now) }
            servedRuns = info.runs
            baseRuns = info.runs
            crashes.removeAll { look.now - $0 > Self.crashWindow }
        } else if baseRuns == nil {
            // The launch in sight is not known to have served.
            baseRuns = max(0, info.runs - 1)
        }
    }

    private func loops(_ info: JobInfo, _ look: Observation) -> Bool {
        guard info.lastExit.isFailure else { return false }
        // The launch under way has not failed yet.
        let failed = info.runs - (baseRuns ?? info.runs) - (info.pid == nil ? 0 : 1)
        let recent = crashes.filter { look.now - $0 <= Self.crashWindow }.count
        return failed >= Self.failedLaunchLimit || recent >= Self.crashLimit
    }
}
