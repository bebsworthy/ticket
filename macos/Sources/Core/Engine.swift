import Foundation
import os

/// Runs the machine against the real world: looks, feeds it, performs its
/// effects one at a time, follows the change feed and publishes snapshots.
/// Nothing here runs on the main thread.
public actor Engine {
    /// Delays, so tests need not wait for the real ones.
    public struct Timing: Sendable {
        /// Between looks while something is about to change.
        public var unsettled: TimeInterval = 0.5
        /// launchd waits 10 s before it restarts a crashed server.
        public var recovering: TimeInterval = 1
        public var settled: TimeInterval = 10
        /// The feed ends when the server does, so looks only back it up.
        public var following: TimeInterval = 15
        /// How long a burst of frames is collected before one refetch.
        public var debounce: TimeInterval = 0.5
        /// Between refetches while the feed is down.
        public var poll: TimeInterval = 10
        public var backoff: [TimeInterval] = [1, 2, 4, 8, 15, 30]

        public init() {}
    }

    private let config: AppConfig
    private let launchctl: LaunchctlDriving
    private let server: ServerAsking
    private let system: SystemProbing
    private let timing: Timing
    private let files: AgentFiles
    private let log: LogFile
    private let logger = Logger(subsystem: AppConfig.bundleIdentifier, category: "engine")

    private var settings: Settings
    private var machine = Machine()
    private var effects: [Machine.Effect] = []
    private var snapshot = Snapshot()
    private var publishers: [UUID: AsyncStream<Snapshot>.Continuation] = [:]

    private var loop: Task<Void, Never>?
    private var sleeper: Task<Void, Never>?
    private var poked = false
    private var rejected: [String: FileIdentity] = [:]
    private var closed = false

    /// The server being followed; a new one starts afresh.
    private struct Followed: Equatable {
        var port: Int
        var owner: Owner
    }
    private var followed: Followed?
    private var feed: Task<Void, Never>?
    private var poller: Task<Void, Never>?
    private var refresher: Task<Void, Never>?
    private var feedIsUp = false
    private var refreshAgain = false

    public init(
        config: AppConfig, settings: Settings, launchctl: LaunchctlDriving? = nil,
        server: ServerAsking = ServerClient(), system: SystemProbing = SystemProbe(),
        timing: Timing = Timing()
    ) {
        self.config = config
        self.settings = settings
        self.launchctl = launchctl ?? Launchctl(label: config.label)
        self.server = server
        self.system = system
        self.timing = timing
        files = AgentFiles(config)
        log = LogFile(config.logFile)
    }

    // MARK: - For the UI

    /// The current snapshot, then every change. Only the newest is kept for
    /// a slow reader.
    public func snapshots() -> AsyncStream<Snapshot> {
        let (stream, continuation) = AsyncStream.makeStream(
            of: Snapshot.self, bufferingPolicy: .bufferingNewest(1))
        let id = UUID()
        continuation.yield(snapshot)
        publishers[id] = continuation
        continuation.onTermination = { [weak self] _ in
            Task { await self?.forget(publisher: id) }
        }
        return stream
    }

    private func forget(publisher id: UUID) { publishers[id] = nil }

    public func run() {
        guard loop == nil, !closed else { return }
        loop = Task { await self.mainLoop() }
    }

    public func start() { command(.start) }
    public func stop() { command(.stop) }
    public func restart() { command(.restart) }

    private func command(_ event: Machine.Event) {
        guard !closed else { return }
        effects += machine.handle(event)
        publish()
        poke()
    }

    /// The port or the binary changed: the plist follows (it is what login
    /// uses); a running server keeps going until it is restarted.
    public func update(_ settings: Settings) async throws {
        guard !closed else { return }
        self.settings = settings
        _ = machine.handle(.settingsChanged)
        poke()
        if let agent = await agent() { try files.refresh(agent) }
    }

    /// Move the plist. Throws what went wrong; the snapshot says what is.
    public func setStartsAtLogin(_ on: Bool) async throws {
        defer { publish() }
        try files.setStartsAtLogin(on, agent: await agent())
    }

    /// Look and refetch now: after waking up, or when the menu opens.
    public func refresh(reconnect: Bool = false) {
        guard !closed else { return }
        if reconnect, followed != nil { startFeed() }
        requestInbox()
        poke()
    }

    /// Stop everything the engine runs. With `stopServer` the own agent, if
    /// any, is booted out and waited for, for at most `limit` seconds.
    public func shutdown(stopServer: Bool, limit: TimeInterval = 8) async {
        guard !closed else { return }
        closed = true
        unfollow()
        loop?.cancel()
        poke()
        if stopServer {
            // An effect under way (a launchctl call) ends by its own timeout.
            await loop?.value
            await bootOutAndWait(limit: limit)
        }
        for publisher in publishers.values { publisher.finish() }
        publishers = [:]
    }

    private func bootOutAndWait(limit: TimeInterval) async {
        let job = await launchctl.job()
        guard job != .notLoaded else { return }
        let deadline = Date().addingTimeInterval(limit)
        if let error = await launchctl.bootout() {
            logger.error("bootout on quit: \(error, privacy: .public)")
        }
        while Date() < deadline {
            let alive = job.info?.pid.map { system.isAlive($0) } ?? false
            if !alive, await launchctl.job() == .notLoaded { return }
            try? await Task.sleep(nanoseconds: 100_000_000)
        }
    }

    // MARK: - The loop

    private func mainLoop() async {
        while !closed {
            while !closed, !effects.isEmpty {
                await perform(effects.removeFirst())
            }
            guard !closed else { return }
            let epoch = machine.epoch
            let look = await observe()
            guard !closed else { return }
            let before = machine.state
            effects += machine.handle(.observed(look, epoch: epoch))
            if machine.state != before { note(look) }
            snapshot.binary = look.binary
            publish()
            follow()
            log.trim()
            if effects.isEmpty { await pause(interval) }
        }
    }

    private var interval: TimeInterval {
        if machine.state == .starting(recovering: true) { return timing.recovering }
        if machine.isUnsettled { return timing.unsettled }
        return machine.state.running != nil && feedIsUp ? timing.following : timing.settled
    }

    /// Sleep until the time is up or something happened.
    private func pause(_ seconds: TimeInterval) async {
        if poked {
            poked = false
            return
        }
        let sleeper = Task<Void, Never> {
            try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
        }
        self.sleeper = sleeper
        await sleeper.value
        self.sleeper = nil
        poked = false
    }

    private func poke() {
        poked = true
        sleeper?.cancel()
    }

    private func note(_ look: Observation) {
        logger.info(
            "state \(String(describing: self.machine.state), privacy: .public) from \(String(describing: look), privacy: .public)"
        )
    }

    /// The order matters. The process being stopped is checked before the
    /// port, so an answer cannot come from it once it reads as gone; the
    /// socket is checked after, so a server that answered is recognised.
    private func observe() async -> Observation {
        if settings.binaryPath == nil { await discoverBinary() }
        var job = await launchctl.job()
        let alive = machine.stoppingPid.map { system.isAlive($0) } ?? false
        var port = portToProbe(job)
        var probe = await server.probe(port: port)
        if probe == .ticket, job == .notLoaded, machine.state.running?.owner != .foreign {
            // Loaded (at login) between the two looks?
            job = await launchctl.job()
            if portToProbe(job) != port {
                port = portToProbe(job)
                probe = await server.probe(port: port)
            }
        }
        var look = Observation(
            job: job, probe: probe, port: port, wantedPort: settings.port,
            binary: Binary.observe(path: settings.binaryPath, system: system),
            stoppingAlive: alive, now: Date().timeIntervalSince1970)
        if let info = job.info {
            if let pid = info.pid {
                look.jobListens = system.listens(pid, port: port)
                if look.jobListens, let path = info.binaryPath {
                    look.stale = Staleness.isStale(
                        process: system.process(pid), installed: system.file(path))
                }
            } else if info.lastExit.isFailure {
                look.logError = log.lastError
            }
        }
        return look
    }

    /// A loaded job that runs, or will, is where its own arguments say; a
    /// finished one is history.
    private func portToProbe(_ job: JobObservation) -> Int {
        guard let info = job.info, info.pid != nil || info.lastExit != .code(0) else {
            return settings.port
        }
        return info.port ?? settings.port
    }

    private func perform(_ effect: Machine.Effect) async {
        switch effect {
        case .bootstrap:
            let error = await bootstrap()
            if let error { logger.error("bootstrap: \(error, privacy: .public)") }
            effects += machine.handle(.bootstrapped(error: error))
        case .bootout:
            let error = await launchctl.bootout()
            if let error { logger.error("bootout: \(error, privacy: .public)") }
            effects += machine.handle(.bootedOut(error: error))
        }
        publish()
    }

    private func bootstrap() async -> String? {
        guard let agent = await agent() else { return "ticket was not found" }
        do {
            try log.rotate()
            let plist = try files.write(agent)
            let error = await launchctl.bootstrap(plist)
            // Moved by the login setting in between?
            if error != nil, let moved = files.current, moved != plist {
                return await launchctl.bootstrap(moved)
            }
            return error
        } catch { return error.localizedDescription }
    }

    /// The agent the settings ask for; `nil` without a binary. Settings are
    /// read last, so a change made meanwhile counts.
    private func agent() async -> LaunchAgent? {
        if settings.binaryPath == nil { await discoverBinary() }
        var removed: [String] = []
        for name in LaunchAgent.scopedVariables {
            if await launchctl.sessionVariable(name) != nil { removed.append(name) }
        }
        guard let path = settings.binaryPath else { return nil }
        return LaunchAgent(
            label: config.label, binaryPath: path, port: settings.port, logFile: config.logFile,
            environment: settings.serverEnvironment.merging(config.serverEnvironment) { $1 },
            removedVariables: removed)
    }

    /// A program that turned out not to be ticket is not run again until it
    /// changes.
    private func discoverBinary() async {
        for path in Binary.candidates(home: config.home) {
            guard system.isExecutableFile(path), let file = system.file(path), rejected[path] != file
            else { continue }
            guard await Binary.problem(at: path, system: system) == nil else {
                rejected[path] = file
                continue
            }
            if settings.binaryPath == nil { settings.binaryPath = path }
            return
        }
    }

    private func publish() {
        snapshot.state = machine.state
        snapshot.startsAtLogin = files.startsAtLogin
        for publisher in publishers.values { publisher.yield(snapshot) }
    }

    // MARK: - Following a server

    /// Start, keep or drop the feed to match the state.
    private func follow() {
        guard let running = machine.state.running else {
            if followed != nil {
                unfollow()
                publish()
            }
            return
        }
        let target = Followed(port: running.port, owner: running.owner)
        guard target != followed else { return }
        unfollow()
        followed = target
        startFeed()
        poller = Task { await self.pollWhileDown(target) }
        requestInbox()
        publish()
    }

    private func unfollow() {
        followed = nil
        feed?.cancel()
        feed = nil
        poller?.cancel()
        poller = nil
        refresher?.cancel()
        refresher = nil
        feedIsUp = false
        refreshAgain = false
        snapshot.inbox = .unknown
    }

    private func startFeed() {
        feed?.cancel()
        feedIsUp = false
        guard let target = followed else { return }
        feed = Task { await self.followFeed(target) }
    }

    /// Reads the feed, again and again. Every frame, the greeting included,
    /// asks for one refetch.
    private func followFeed(_ target: Followed) async {
        var failures = 0
        while !Task.isCancelled, followed == target {
            do {
                for try await _ in server.events(port: target.port) {
                    guard !Task.isCancelled, followed == target else { return }
                    failures = 0
                    feedIsUp = true
                    requestInbox()
                }
            } catch { logger.info("feed: \(String(describing: error), privacy: .public)") }
            guard !Task.isCancelled, followed == target else { return }
            if feedIsUp {
                feedIsUp = false
                poke()
            }
            let wait = timing.backoff[min(failures, timing.backoff.count - 1)]
            failures += 1
            try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
        }
    }

    private func pollWhileDown(_ target: Followed) async {
        while true {
            try? await Task.sleep(nanoseconds: UInt64(timing.poll * 1_000_000_000))
            guard !Task.isCancelled, followed == target else { return }
            if !feedIsUp { requestInbox() }
        }
    }

    /// One refetch at a time; what is asked for meanwhile is one more.
    private func requestInbox() {
        guard let target = followed else { return }
        guard refresher == nil else {
            refreshAgain = true
            return
        }
        refresher = Task { await self.fetchInbox(target) }
    }

    private func fetchInbox(_ target: Followed) async {
        repeat {
            try? await Task.sleep(nanoseconds: UInt64(timing.debounce * 1_000_000_000))
            guard !Task.isCancelled, followed == target else { return }
            refreshAgain = false
            let answer = await server.inbox(port: target.port)
            guard !Task.isCancelled, followed == target else { return }
            snapshot.inbox = snapshot.inbox.receiving(answer)
            publish()
        } while refreshAgain
        refresher = nil
    }
}
