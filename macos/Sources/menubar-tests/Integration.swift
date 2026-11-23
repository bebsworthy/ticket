import Darwin
import Foundation

@testable import Core

/// Drives a real launchd agent with a throwaway label, against a hermetic
/// `ticket` world on spare ports. The label is booted out and its files are
/// deleted however the run ends (short of SIGKILL).
func runIntegration(ticket: String?) async -> Bool {
    guard let ticket, FileManager.default.isExecutableFile(atPath: ticket) else {
        print("usage: menubar-tests integration /absolute/path/to/ticket")
        return false
    }
    let world: World
    do { world = try World(ticket: ticket) } catch {
        print("no world: \(error)")
        return false
    }
    let interrupted = [SIGINT, SIGTERM, SIGHUP].map { number in
        signal(number, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: number, queue: .global())
        source.setEventHandler {
            world.cleanUpNow()
            exit(130)
        }
        source.resume()
        return source
    }
    var steps: [Test] = []
    for step in integrationSteps {
        steps.append(
            Test(step.name) {
                let started = Date()
                do { try await step.body(world) } catch { expect(false, "threw \(error)") }
                await world.reset()
                print(String(format: "  %5.1f s  %@", Date().timeIntervalSince(started), step.name))
            })
    }
    let filter = CommandLine.arguments.dropFirst(3).first
    let ok = await run(steps, only: filter)
    interrupted.forEach { $0.cancel() }
    world.cleanUpNow()
    let left = await world.launchctl.job()
    print(left == .notLoaded ? "label gone: \(world.config.label)" : "LEFT BEHIND: \(world.config.label)")
    return ok && left == .notLoaded
}

final class World: @unchecked Sendable {
    let root: URL
    var config: AppConfig
    let launchctl: Launchctl
    /// A copy that can be replaced.
    let binary: String
    let source: String
    private let lock = NSLock()
    private var engines: [Engine] = []
    private var children: [Child] = []

    init(ticket: String) throws {
        let base = URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath()
        root = base.appendingPathComponent("ticket-menubar-integration-\(UUID().uuidString)")
        let name = "dev.ticket.menubar.test.\(UUID().uuidString.prefix(8).lowercased())"
        source = ticket
        launchctl = Launchctl(label: name)
        let home = root.appendingPathComponent("home")
        for directory in ["home", "bin", "models", "AAA"] {
            try FileManager.default.createDirectory(
                at: root.appendingPathComponent(directory), withIntermediateDirectories: true)
        }
        try Data("[user]\n\tname = Ada Integration\n\temail = ada@example.invalid\n".utf8)
            .write(to: home.appendingPathComponent(".gitconfig"))
        config = AppConfig.standard(home: home)
        config.label = name
        config.defaultPort = try freePort()
        config.settingsFile = root.appendingPathComponent("settings.plist")
        config.serverEnvironment = [
            "HOME": home.path, "TICKET_REGISTRY": root.appendingPathComponent("registry").path,
            "TICKET_EMBED_MODELS_DIR": root.appendingPathComponent("models").path,
        ]
        config.isHermetic = true
        binary = root.appendingPathComponent("bin/ticket").path
        try FileManager.default.copyItem(atPath: ticket, toPath: binary)
        try command(["init", "AAA", "--path", root.appendingPathComponent("AAA").path])
        try command(["task", "new", "A task"])
    }

    var port: Int { config.defaultPort }
    var settings: Settings { Settings(port: port, binaryPath: binary) }

    private func child(_ arguments: [String]) -> Child {
        let child = Child(source, arguments)
        child.process.currentDirectoryURL = root.appendingPathComponent("AAA")
        child.process.environment = config.serverEnvironment.merging(["PATH": "/usr/bin:/bin"]) { $1 }
        return child
    }

    func command(_ arguments: [String]) throws {
        let child = child(arguments)
        try child.process.run()
        guard child.wait(30), child.process.terminationStatus == 0 else {
            child.end()
            throw POSIXError(.EINVAL)
        }
    }

    /// A `ticket serve` as a human starts one in a terminal.
    func serveByHand() throws -> Child {
        let child = child(["serve", "--no-open", "--port", String(port)])
        try child.process.run()
        lock.withLock { children.append(child) }
        return child
    }

    /// An engine on the real launchd and the real clock.
    func engine(_ settings: Settings? = nil) async -> (Engine, Watcher) {
        let engine = Engine(config: config, settings: settings ?? self.settings)
        lock.withLock { engines.append(engine) }
        let watcher = await Watcher(engine)
        await engine.run()
        return (engine, watcher)
    }

    func agent(binary: String? = nil) -> LaunchAgent {
        LaunchAgent(
            label: config.label, binaryPath: binary ?? self.binary, port: port, logFile: config.logFile,
            environment: config.serverEnvironment)
    }

    /// Everything off and gone, on a fresh port.
    func reset() async {
        let (engines, children) = lock.withLock {
            defer { (self.engines, self.children) = ([], []) }
            return (self.engines, self.children)
        }
        for engine in engines { await engine.shutdown(stopServer: false) }
        for child in children { child.end() }
        let pid = await launchctl.job().info?.pid
        _ = await launchctl.bootout()
        let gone = await eventually(15) {
            guard await launchctl.job() == .notLoaded else { return false }
            return pid.map { !SystemProbe().isAlive($0) } ?? true
        }
        expect(gone, "the label could not be booted out")
        for file in [config.loginPlist, config.supportPlist] {
            try? FileManager.default.removeItem(at: file)
        }
        config.defaultPort = (try? freePort()) ?? config.defaultPort
    }

    func cleanUpNow() {
        for child in lock.withLock({ children }) { child.end() }
        let bootout = Child("/bin/launchctl", ["bootout", "gui/\(getuid())/\(config.label)"])
        if (try? bootout.process.run()) != nil { _ = bootout.wait(15) }
        try? FileManager.default.removeItem(at: root)
    }

    func json(_ path: String, post: String? = nil) async throws -> [String: Any] {
        var request = URLRequest(url: ServerURL.api(port: port, path: path))
        request.timeoutInterval = 5
        if let post {
            request.httpMethod = "POST"
            request.httpBody = Data(post.utf8)
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        // Not `shared`, which leaves a cache in the real ~/Library.
        let session = URLSession(configuration: .ephemeral)
        defer { session.invalidateAndCancel() }
        let (data, _) = try await session.data(for: request)
        return try JSONSerialization.jsonObject(with: data) as? [String: Any] ?? [:]
    }

    func isLoaded() async -> Bool { await launchctl.job() != .notLoaded }
}

extension Watcher {
    var ownPid: Int32? {
        if case .own(let pid) = state.running?.owner { return pid }
        return nil
    }
}

extension ServerState {
    var isRunningOwn: Bool { running?.isOwn == true && running?.answers == true }
}

private struct Step {
    let name: String
    let body: @Sendable (World) async throws -> Void

    init(_ name: String, _ body: @escaping @Sendable (World) async throws -> Void) {
        self.name = name
        self.body = body
    }
}

private let integrationSteps: [Step] = [
    Step("opening starts nothing; start, serve, stop, gone") { world in
        let (engine, ui) = await world.engine()
        await ui.reaches("stopped") { $0.state == .stopped }
        try await Task.sleep(nanoseconds: 1_000_000_000)
        expect(await !world.isLoaded(), "opening loaded something")
        await engine.start()
        await ui.reaches("running", 20) { $0.state.isRunningOwn }
        guard let pid = ui.ownPid else { return }

        let health = try await world.json("/api/health")
        let served = (health["data"] as? [String: Any])?["served"]
        expect(served is NSNull, "serves every project, not \(String(describing: served))")
        await ui.reaches("the project") { $0.inbox.value?.projects.map(\.code) == ["AAA"] }
        expect(ui.snapshot.state.running?.stale == false)
        expect(ui.snapshot.state.running?.settingsChanged == false)

        // What the process was given.
        expectEqual(workingDirectory(pid), "/")
        expectEqual(openFlags(pid, descriptor: 1).map { $0 & O_APPEND != 0 }, true, "the log is appended to")
        let shown = await ProcessRunner.run("/bin/ps", ["-Eww", "-o", "command=", "-p", String(pid)], timeout: 5)
        let words = shown.output.split(separator: " ").map(String.init)
        expect(words.contains("HOME=\(world.config.home.path)"), shown.output)
        expect(!words.contains { $0.hasPrefix("TICKET_PROJECT=") || $0.hasPrefix("TICKET_WORKTREE=") || $0.hasPrefix("TICKET_ACTOR=") })

        // Who a write in the browser is from: git's user.name, as in a shell.
        let made = try await world.json("/api/projects/AAA/tasks", post: #"{"title":"From the web"}"#)
        let id = (made["data"] as? [String: Any])?["id"] as? String ?? ""
        let claimed = try await world.json("/api/projects/AAA/tasks/\(id)/claim", post: "{}")
        expect("\(claimed)".contains("Ada Integration"), "\(made) \(claimed)")

        await engine.stop()
        await ui.reaches("stopped", 20) { $0.state == .stopped }
        expect(await !world.isLoaded())
        expect(!SystemProbe().isAlive(pid))
        expect(FileManager.default.fileExists(atPath: world.config.logFile.path))
        // Again, at once.
        await engine.start()
        await ui.reaches("running", 20) { $0.state.isRunningOwn }
        expect(ui.ownPid != pid)
    },
    Step("SIGKILL: launchd restarts it, and the app says so") { world in
        let (engine, ui) = await world.engine()
        await ui.reaches("stopped") { $0.state == .stopped }
        await engine.start()
        await ui.reaches("running", 20) { $0.state.isRunningOwn }
        guard let pid = ui.ownPid else { return }
        kill(pid, SIGKILL)
        await ui.reaches("recovering", 10) { $0.state == .starting(recovering: true) }
        await ui.reaches("running again", 30) { $0.state.isRunningOwn }
        expect(ui.ownPid != nil && ui.ownPid != pid)
        // A clean exit is not restarted.
        guard let next = ui.ownPid else { return }
        kill(next, SIGTERM)
        await ui.reaches("stopped", 20) { $0.state == .stopped }
        await engine.start()
        await ui.reaches("started over a finished job", 20) { $0.state.isRunningOwn }
    },
    Step("quit leaves it, the next start of the app adopts it") { world in
        let (engine, ui) = await world.engine()
        await ui.reaches("stopped") { $0.state == .stopped }
        await engine.start()
        await ui.reaches("running", 20) { $0.state.isRunningOwn }
        guard let pid = ui.ownPid else { return }
        await engine.shutdown(stopServer: false)
        expect(SystemProbe().isAlive(pid))
        let (second, seen) = await world.engine()
        await seen.reaches("adopted", 5) { $0.state.isRunningOwn }
        expectEqual(seen.ownPid, pid)
        expectEqual(await world.launchctl.job().info?.runs, 1)
        await second.shutdown(stopServer: true)
        expect(await !world.isLoaded(), "quit with stop waits")
        expect(!SystemProbe().isAlive(pid))
    },
    Step("a newer binary is noticed, a restart runs it") { world in
        let (engine, ui) = await world.engine()
        await ui.reaches("stopped") { $0.state == .stopped }
        await engine.start()
        await ui.reaches("running", 20) { $0.state.isRunningOwn }
        let pid = ui.ownPid
        // As `cargo install` does it.
        let next = world.binary + ".next"
        try FileManager.default.copyItem(atPath: world.source, toPath: next)
        try FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: next)
        expectEqual(rename(next, world.binary), 0)
        await engine.refresh()
        await ui.reaches("stale", 10) { $0.state.running?.stale == true }
        expectEqual(ui.ownPid, pid, "only noticed")
        await engine.restart()
        await ui.reaches("running the new one", 30) { $0.state.isRunningOwn && $0.state.running?.stale == false }
        expect(ui.ownPid != pid)
    },
    Step("the login setting moves the file and nothing else") { world in
        let (engine, ui) = await world.engine()
        await ui.reaches("stopped") { $0.state == .stopped }
        try await engine.setStartsAtLogin(true)
        await ui.reaches("at login") { $0.startsAtLogin }
        expect(await !world.isLoaded(), "the file alone starts nothing")
        await engine.start()
        await ui.reaches("running", 20) { $0.state.isRunningOwn }
        let pid = ui.ownPid
        for on in [false, true, false] {
            try await engine.setStartsAtLogin(on)
            expectEqual(AgentFiles(world.config).startsAtLogin, on)
            let lint = await ProcessRunner.run(
                "/usr/bin/plutil", ["-lint", AgentFiles(world.config).current?.path ?? "none"], timeout: 5)
            expectEqual(lint.status, 0, lint.output)
        }
        expectEqual(await world.launchctl.job().info?.pid, pid)
        await engine.stop()
        await ui.reaches("stopped", 20) { $0.state == .stopped }
        try await engine.setStartsAtLogin(true)
        // What login does with the file.
        expectEqual(await world.launchctl.bootstrap(world.config.loginPlist), nil)
        await engine.refresh()
        await ui.reaches("seen", 20) { $0.state.isRunningOwn }
    },
    Step("another port applies at the restart") { world in
        let (engine, ui) = await world.engine()
        await ui.reaches("stopped") { $0.state == .stopped }
        await engine.start()
        await ui.reaches("running", 20) { $0.state.isRunningOwn }
        var settings = world.settings
        settings.port = try freePort()
        try await engine.update(settings)
        await ui.reaches("told", 10) { $0.state.running?.settingsChanged == true }
        expectEqual(ui.state.running?.port, world.port)
        await engine.restart()
        await ui.reaches("moved", 30) { $0.state.isRunningOwn && $0.state.running?.port == settings.port }
        expectEqual(ui.state.running?.settingsChanged, false)
    },
    Step("a port conflict fails, with the reason, and is booted out") { world in
        let stub = try StubServer(port: world.port)
        defer { stub.stop() }
        let (engine, ui) = await world.engine()
        await ui.reaches("failed", 10) { $0.state == .failed(.portInUse(port: world.port)) }
        await engine.start()
        await ui.reaches("still", 10) { $0.state == .failed(.portInUse(port: world.port)) }
        expect(await !world.isLoaded(), "nothing was started over it")
        // Loaded all the same, as at login.
        let plist = try AgentFiles(world.config).write(world.agent())
        expectEqual(await world.launchctl.bootstrap(plist), nil)
        await engine.refresh()
        let out = await eventually(20) { await !world.isLoaded() }
        expect(out, "launchd keeps trying")
        await ui.reaches("failed", 10) { $0.state == .failed(.portInUse(port: world.port)) }
        expect(LogFile(world.config.logFile).lastError?.contains("in use") == true)
    },
    Step("a binary that cannot run fails once, with the log's reason") { world in
        let bad = world.root.appendingPathComponent("bin/bad").path
        try Data("#!/bin/sh\necho 'error: no luck' >&2\nexit 1\n".utf8).write(to: URL(fileURLWithPath: bad))
        chmod(bad, 0o755)
        let (engine, ui) = await world.engine(Settings(port: world.port, binaryPath: bad))
        await ui.reaches("stopped") { $0.state == .stopped }
        await engine.start()
        await ui.reaches("failed", 20) {
            $0.state == .failed(.crashed(exit: .code(1), log: "no luck", loop: false))
        }
        expect(await !world.isLoaded())
        await engine.shutdown(stopServer: false)
        // At login nobody watches the first launch: the loop is ended.
        let plist = try AgentFiles(world.config).write(world.agent(binary: bad))
        expectEqual(await world.launchctl.bootstrap(plist), nil)
        let (_, second) = await world.engine(Settings(port: world.port, binaryPath: bad))
        await second.reaches("loop ended", 60) {
            $0.state == .failed(.crashed(exit: .code(1), log: "no luck", loop: true))
        }
        expect(await !world.isLoaded())
    },
    Step("a missing binary never reaches launchd") { world in
        let (engine, ui) = await world.engine(Settings(port: world.port, binaryPath: "/nonexistent/ticket"))
        await ui.reaches("failed", 10) { $0.state == .failed(.binaryMissing("/nonexistent/ticket")) }
        await engine.start()
        try await Task.sleep(nanoseconds: 1_500_000_000)
        expect(await !world.isLoaded())
        expectEqual(ui.state, .failed(.binaryMissing("/nonexistent/ticket")))
    },
    Step("a server started elsewhere is used and never touched") { world in
        let child = try world.serveByHand()
        let (engine, ui) = await world.engine()
        await ui.reaches("foreign", 20) { $0.state.running?.owner == .foreign }
        await ui.reaches("its projects") { $0.inbox.value?.projects.map(\.code) == ["AAA"] }
        expectEqual(ui.state.running?.stale, false)
        for _ in 0..<3 {
            await engine.stop()
            await engine.restart()
            await engine.start()
        }
        try await Task.sleep(nanoseconds: 1_000_000_000)
        await engine.shutdown(stopServer: true)
        expect(child.isRunning)
        expect(await !world.isLoaded())
        child.end()
    },
    Step("while it starts, our own server is never taken for a foreign one") { world in
        let (engine, ui) = await world.engine()
        await ui.reaches("stopped") { $0.state == .stopped }
        for _ in 0..<3 {
            await engine.start()
            let deadline = Date().addingTimeInterval(20)
            var states: [ServerState] = []
            while Date() < deadline, !ui.state.isRunningOwn {
                if states.last != ui.state { states.append(ui.state) }
                try await Task.sleep(nanoseconds: 2_000_000)
            }
            expect(ui.state.isRunningOwn)
            expectEqual(states.filter { $0 != .stopped }, [.starting(recovering: false)])
            await engine.stop()
            await ui.reaches("stopped", 20) { $0.state == .stopped }
        }
    },
]

// MARK: - What the kernel says

private func workingDirectory(_ pid: Int32) -> String? {
    var info = proc_vnodepathinfo()
    let size = Int32(MemoryLayout<proc_vnodepathinfo>.size)
    guard proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, &info, size) == size else { return nil }
    return withUnsafeBytes(of: &info.pvi_cdir.vip_path) {
        String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self)
    }
}

private func openFlags(_ pid: Int32, descriptor: Int32) -> Int32? {
    var info = vnode_fdinfowithpath()
    let size = Int32(MemoryLayout<vnode_fdinfowithpath>.size)
    guard proc_pidfdinfo(pid, descriptor, PROC_PIDFDVNODEPATHINFO, &info, size) == size else { return nil }
    return Int32(bitPattern: info.pfi.fi_openflags)
}
