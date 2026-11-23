import Foundation

@testable import Core

/// launchd with one job, whose process is this test process: a stub server
/// that really holds its socket stands in for `ticket serve`.
final class FakeLaunchctl: LaunchctlDriving, @unchecked Sendable {
    private let lock = NSLock()
    private var job_: JobObservation = .notLoaded
    private var calls_: [String] = []
    private var server: StubServer?
    let port: Int
    var variables: [String: String] = [:]
    /// Called instead of serving on bootstrap.
    var onBootstrap: (@Sendable (FakeLaunchctl) -> String?)?

    init(port: Int) { self.port = port }

    var calls: [String] { lock.withLock { calls_ } }
    var serving: StubServer? { lock.withLock { server } }
    var arguments: [String] { ["/bin/echo", "serve", "--no-open", "--port", String(port)] }

    func set(_ job: JobObservation) { lock.withLock { job_ = job } }

    func serve(runs: Int = 1) throws {
        let stub = try ticketStub(port: port)
        lock.withLock {
            server = stub
            job_ = .loaded(JobInfo(pid: getpid(), runs: runs, arguments: arguments))
        }
    }

    func crash(runs: Int = 1) {
        lock.withLock {
            server?.stop()
            server = nil
            job_ = .loaded(JobInfo(runs: runs, lastExit: .signal("Killed: 9"), arguments: arguments))
        }
    }

    func job() async -> JobObservation { lock.withLock { job_ } }

    func bootstrap(_ plist: URL) async -> String? {
        lock.withLock { calls_.append("bootstrap") }
        if let onBootstrap { return onBootstrap(self) }
        do { try serve() } catch { return "\(error)" }
        return nil
    }

    func bootout() async -> String? {
        lock.withLock {
            calls_.append("bootout")
            server?.stop()
            server = nil
            job_ = .notLoaded
        }
        return nil
    }

    func sessionVariable(_ name: String) async -> String? { variables[name] }
}

/// The real system, except that this process is never "still stopping".
struct TestSystem: SystemProbing {
    let probe = SystemProbe()
    func isAlive(_ pid: Int32) -> Bool { pid != getpid() && probe.isAlive(pid) }
    func listens(_ pid: Int32, port: Int) -> Bool { probe.listens(pid, port: port) }
    func process(_ pid: Int32) -> ProcessIdentity? { probe.process(pid) }
    func file(_ path: String) -> FileIdentity? { probe.file(path) }
    func isExecutableFile(_ path: String) -> Bool { probe.isExecutableFile(path) }
}

var quick: Engine.Timing {
    var timing = Engine.Timing()
    timing.unsettled = 0.03
    timing.recovering = 0.03
    timing.settled = 0.05
    timing.following = 0.2
    timing.debounce = 0.02
    timing.poll = 0.1
    timing.backoff = [0.05, 0.1]
    return timing
}

/// The latest snapshot, as a UI would keep it.
final class Watcher: @unchecked Sendable {
    private let lock = NSLock()
    private var latest = Snapshot()
    private var task: Task<Void, Never>?

    init(_ engine: Engine) async {
        let snapshots = await engine.snapshots()
        task = Task { [weak self] in
            for await snapshot in snapshots { self?.keep(snapshot) }
        }
    }

    private func keep(_ snapshot: Snapshot) { lock.withLock { latest = snapshot } }
    var snapshot: Snapshot { lock.withLock { latest } }
    var state: ServerState { snapshot.state }
    var toDecide: Int? { snapshot.inbox.value?.toDecide }

    func reaches(_ what: String, _ limit: TimeInterval = 5, file: StaticString = #filePath, line: UInt = #line, _ ok: (Snapshot) -> Bool) async {
        let got = await eventually(limit) { ok(snapshot) }
        expect(got, "\(what), still \(snapshot)", file: file, line: line)
    }
}

func withEngine(
    _ body: (Engine, FakeLaunchctl, Watcher, AppConfig) async throws -> Void,
    prepare: (FakeLaunchctl) throws -> Void = { _ in }
) async throws {
    try await withTemporaryDirectory { root in
        let port = try freePort()
        let config = testConfig(root, port: port)
        let launchctl = FakeLaunchctl(port: port)
        try prepare(launchctl)
        let engine = Engine(
            config: config, settings: Settings(port: port, binaryPath: "/bin/echo"), launchctl: launchctl,
            system: TestSystem(), timing: quick)
        let watcher = await Watcher(engine)
        await engine.run()
        do { try await body(engine, launchctl, watcher, config) } catch { expect(false, "threw \(error)") }
        await engine.shutdown(stopServer: false)
        launchctl.serving?.stop()
    }
}

let engineTests: [Test] = [
    Test("engine: start, questions, stop") {
        try await withEngine { engine, launchctl, ui, config in
            await ui.reaches("stopped") { $0.state == .stopped }
            try await Task.sleep(nanoseconds: 300_000_000)
            expectEqual(launchctl.calls, [], "opening starts nothing")
            expectEqual(AgentFiles(config).current, nil, "and writes nothing")
            await engine.start()
            await ui.reaches("running") { $0.state.running?.isOwn == true }
            await ui.reaches("questions") { $0.inbox.value?.toDecide == 1 }
            expectEqual(AgentFiles(config).current, config.supportPlist)
            expectEqual(launchctl.serving?.feeds, 1)
            await engine.stop()
            await ui.reaches("stopped") { $0.state == .stopped && $0.inbox == .unknown }
            expectEqual(launchctl.calls, ["bootstrap", "bootout"])
        }
    },
    Test("engine: adopts a running server and leaves it on quit") {
        try await withEngine { engine, launchctl, ui, _ in
            await ui.reaches("running") { $0.state.running?.isOwn == true }
            await ui.reaches("questions") { $0.inbox.value?.toDecide == 1 }
            await engine.shutdown(stopServer: false)
            expectEqual(launchctl.calls, [])
            expect(await eventually { launchctl.serving?.feeds == 0 }, "its feed is closed")
            let seen = launchctl.serving?.requests("/api/health")
            try await Task.sleep(nanoseconds: 400_000_000)
            expectEqual(launchctl.serving?.requests("/api/health"), seen, "and nothing goes on")
            await engine.start()
            await engine.stop()
            expectEqual(launchctl.calls, [])
        } prepare: { try $0.serve() }
    },
    Test("engine: quit can stop it, and waits") {
        try await withEngine { engine, launchctl, ui, _ in
            await ui.reaches("running") { $0.state.running?.isOwn == true }
            await engine.shutdown(stopServer: true)
            expectEqual(launchctl.calls, ["bootout"])
            let job = await launchctl.job()
            expectEqual(job, .notLoaded)
        } prepare: { try $0.serve() }
    },
    Test("engine: a foreign server is used and never touched") {
        let holder = Holder<StubServer>()
        try await withEngine { engine, launchctl, ui, _ in
            await ui.reaches("running") { $0.state.running?.owner == .foreign }
            await ui.reaches("questions") { $0.inbox.value?.toDecide == 1 }
            await engine.stop()
            await engine.restart()
            await engine.start()
            await engine.shutdown(stopServer: true)
            expectEqual(launchctl.calls, [])
            expect(holder.value?.requests("/api/health") ?? 0 > 0)
        } prepare: { holder.value = try ticketStub(port: $0.port) }
        holder.value?.stop()
    },
    Test("engine: something else on the port") {
        let holder = Holder<StubServer>()
        try await withEngine { engine, launchctl, ui, config in
            await ui.reaches("failed") { $0.state == .failed(.portInUse(port: config.defaultPort)) }
            await engine.start()
            try await Task.sleep(nanoseconds: 300_000_000)
            expectEqual(ui.state, .failed(.portInUse(port: config.defaultPort)))
            expectEqual(launchctl.calls, [])
            holder.value?.stop()
            await ui.reaches("stopped") { $0.state == .stopped }
        } prepare: { holder.value = try StubServer(port: $0.port) }
    },
    Test("engine: the log says why a start failed") {
        try await withEngine { engine, launchctl, ui, config in
            launchctl.onBootstrap = { fake in
                try? Data("error: no luck\n".utf8).write(to: config.logFile)
                fake.set(.loaded(JobInfo(runs: 1, lastExit: .code(1), arguments: fake.arguments)))
                return nil
            }
            await ui.reaches("stopped") { $0.state == .stopped }
            await engine.start()
            await ui.reaches("failed") {
                $0.state == .failed(.crashed(exit: .code(1), log: "no luck", loop: false))
            }
            expectEqual(launchctl.calls, ["bootstrap", "bootout"])
        }
    },
    Test("engine: a crash loop is booted out") {
        try await withEngine { _, launchctl, ui, _ in
            await ui.reaches("running") { $0.state.running?.isOwn == true }
            for run in 1...4 {
                launchctl.crash(runs: run)
                try await Task.sleep(nanoseconds: 120_000_000)
            }
            await ui.reaches("failed") {
                if case .failed(.crashed(_, _, true)) = $0.state { return true }
                return false
            }
            expectEqual(launchctl.calls, ["bootout"])
        } prepare: { try $0.serve() }
    },
    Test("engine: a frame refetches, a burst refetches few times") {
        try await withEngine { _, launchctl, ui, _ in
            await ui.reaches("questions") { $0.inbox.value?.toDecide == 1 }
            guard let server = launchctl.serving else { return expect(false) }
            expect(await eventually { server.feeds == 1 })
            server.set("/api/questions", .json(Fixture.questions.replacingOccurrences(of: #""to_decide":1"#, with: #""to_decide":7"#)))
            server.push(frame)
            await ui.reaches("the new count") { $0.inbox.value?.toDecide == 7 }
            try await Task.sleep(nanoseconds: 200_000_000)
            let before = server.requests("/api/questions")
            for _ in 0..<200 { server.push(frame) }
            try await Task.sleep(nanoseconds: 400_000_000)
            let more = server.requests("/api/questions") - before
            expect((1...8).contains(more), "\(more) refetches for 200 frames")
        } prepare: { try $0.serve() }
    },
    Test("engine: no polling while the feed is up, polling while it is down, then back") {
        try await withEngine { _, launchctl, ui, _ in
            await ui.reaches("questions") { $0.inbox.value?.toDecide == 1 }
            guard let server = launchctl.serving else { return expect(false) }
            expect(await eventually { server.feeds == 1 })
            try await Task.sleep(nanoseconds: 300_000_000)
            var before = server.requests("/api/questions")
            try await Task.sleep(nanoseconds: 500_000_000)
            expectEqual(server.requests("/api/questions"), before)
            server.set("/api/events", .json("{}", status: 503))
            server.dropFeeds()
            before = server.requests("/api/questions")
            expect(await eventually { server.requests("/api/questions") >= before + 3 }, "polls")
            expectEqual(ui.state.running?.isOwn, true)
            server.set("/api/events", .feed([hello]))
            expect(await eventually { server.feeds == 1 }, "reconnects")
        } prepare: { try $0.serve() }
    },
    Test("engine: bad answers keep the last good ones") {
        try await withEngine { engine, launchctl, ui, _ in
            await ui.reaches("questions") { $0.inbox.value?.toDecide == 1 }
            guard let server = launchctl.serving else { return expect(false) }
            for bad in [StubServer.Reply.json("", status: 500), .json("{"), .init(raw: [])] {
                server.set("/api/questions", .json(Fixture.questions))
                await engine.refresh()
                await ui.reaches("recovered") { $0.inbox == .known($0.inbox.value ?? Inbox(), problem: nil) }
                server.set("/api/questions", bad)
                await engine.refresh()
                await ui.reaches("told") {
                    if case .known(let inbox, .some) = $0.inbox { return inbox.toDecide == 1 }
                    return false
                }
            }
            server.set("/api/health", .json("", status: 500))
            try await Task.sleep(nanoseconds: 400_000_000)
            expectEqual(ui.toDecide, 1)
            expectEqual(ui.state.running?.isOwn, true)
        } prepare: { try $0.serve() }
    },
    Test("engine: an older server runs without questions") {
        let holder = Holder<StubServer>()
        try await withEngine { _, _, ui, _ in
            await ui.reaches("unsupported") { $0.state.running != nil && $0.inbox == .unsupported }
            expectEqual(StatusAppearance(ui.snapshot).badge, nil)
        } prepare: {
            holder.value = try StubServer(port: $0.port, routes: ["/api/health": .json(Fixture.health)])
        }
        holder.value?.stop()
    },
    Test("engine: the port setting applies at the next start, and the plist follows") {
        try await withEngine { engine, launchctl, ui, config in
            await ui.reaches("running") { $0.state.running?.isOwn == true }
            try await engine.setStartsAtLogin(true)
            await ui.reaches("login") { $0.startsAtLogin }
            let next = try freePort()
            try await engine.update(Settings(port: next, binaryPath: "/bin/echo"))
            await ui.reaches("told") { $0.state.running?.settingsChanged == true }
            expectEqual(ui.state.running?.port, config.defaultPort, "the server stays where it is")
            let plist = try String(contentsOf: config.loginPlist, encoding: .utf8)
            expect(plist.contains("<string>\(next)</string>"))
            try await engine.setStartsAtLogin(false)
            await ui.reaches("off") { !$0.startsAtLogin }
            expectEqual(AgentFiles(config).current, config.supportPlist)
            expectEqual(launchctl.calls, [], "no setting touches the running server")
        } prepare: { try $0.serve() }
    },
    Test("engine: session variables that would pick a project are removed") {
        try await withEngine { engine, launchctl, ui, config in
            launchctl.variables = ["TICKET_PROJECT": "TCK"]
            await ui.reaches("stopped") { $0.state == .stopped }
            await engine.start()
            await ui.reaches("running") { $0.state.running?.isOwn == true }
            let plist = try String(contentsOf: config.supportPlist, encoding: .utf8)
            expect(plist.contains("<string>-u</string>\n\t\t<string>TICKET_PROJECT</string>"), plist)
        }
    },
    Test("engine: commands from everywhere at once end in one state") {
        try await withEngine { engine, launchctl, ui, _ in
            await withTaskGroup(of: Void.self) { group in
                for index in 0..<60 {
                    group.addTask {
                        switch index % 4 {
                        case 0: await engine.start()
                        case 1: await engine.stop()
                        case 2: await engine.restart()
                        default: await engine.refresh(reconnect: true)
                        }
                    }
                }
            }
            try await Task.sleep(nanoseconds: 200_000_000)
            await engine.stop()
            await ui.reaches("rest") { $0.state == .stopped || $0.state.running?.isOwn == true }
            try await Task.sleep(nanoseconds: 500_000_000)
            await engine.stop()
            await ui.reaches("stopped") { $0.state == .stopped }
            let job = await launchctl.job()
            expectEqual(job, .notLoaded)
        }
    },
]

final class Holder<Value>: @unchecked Sendable { var value: Value? }
