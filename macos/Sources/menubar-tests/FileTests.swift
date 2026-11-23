import Foundation

@testable import Core

func testConfig(_ root: URL, port: Int = 17999, label: String = "dev.ticket.menubar.test.unit") -> AppConfig {
    var config = AppConfig.standard(home: root)
    config.label = label
    config.defaultPort = port
    config.settingsFile = root.appendingPathComponent("settings.plist")
    config.isHermetic = true
    return config
}

let fileTests: [Test] = [
    Test("the plist's place is the login setting") {
        try await withTemporaryDirectory { root in
            let config = testConfig(root)
            let files = AgentFiles(config)
            expectEqual(files.current, nil)
            expect(!files.startsAtLogin)
            expectEqual(try files.refresh(agent0), false)
            expectEqual(files.current, nil, "a refresh creates nothing")

            expectEqual(try files.write(agent0), config.supportPlist)
            expect(!files.startsAtLogin)
            try files.setStartsAtLogin(true, agent: agent0)
            expect(files.startsAtLogin)
            expectEqual(files.current, config.loginPlist)
            expect(!FileManager.default.fileExists(atPath: config.supportPlist.path))
            let mode = try FileManager.default.attributesOfItem(atPath: config.loginPlist.path)[.posixPermissions] as? Int
            expectEqual(mode, 0o644)

            expectEqual(try files.refresh(agent0), false, "already so")
            var agent = agent0
            agent.port = 9000
            expectEqual(try files.refresh(agent), true)
            expectEqual(try Data(contentsOf: config.loginPlist), try agent.propertyList())
            expectEqual(try files.write(agent0), config.loginPlist)

            try files.setStartsAtLogin(false, agent: agent0)
            expect(!files.startsAtLogin)
            expectEqual(files.current, config.supportPlist)
            try files.setStartsAtLogin(false, agent: nil)
            expectEqual(files.current, config.supportPlist)
        }
    },
    Test("a move that fails says so and the setting tells the truth") {
        try await withTemporaryDirectory { root in
            let config = testConfig(root)
            let files = AgentFiles(config)
            do {
                try files.setStartsAtLogin(true, agent: nil)
                expect(false, "nothing to write")
            } catch { expectEqual(error as? AgentFileError, .noBinary) }
            try files.write(agent0)
            // A file where the directory should be.
            try FileManager.default.createDirectory(
                at: config.launchAgentsDirectory.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data().write(to: config.launchAgentsDirectory)
            do {
                try files.setStartsAtLogin(true, agent: agent0)
                expect(false, "cannot be written")
            } catch {}
            expect(!files.startsAtLogin)
            expectEqual(files.current, config.supportPlist)
        }
    },
    Test("the log starts afresh, keeps one, and is bounded") {
        try await withTemporaryDirectory { root in
            let log = LogFile(root.appendingPathComponent("a/serve.log"))
            try log.rotate()
            expectEqual(log.lastError, nil)
            try Data("error: old\n".utf8).write(to: log.url)
            try log.rotate()
            expect(!FileManager.default.fileExists(atPath: log.url.path))
            expectEqual(try String(contentsOf: log.previous, encoding: .utf8), "error: old\n")
            try Data("error: newer\n".utf8).write(to: log.url)
            expectEqual(log.lastError, "newer")
            try log.rotate()
            expectEqual(try String(contentsOf: log.previous, encoding: .utf8), "error: newer\n")

            let long = Data(repeating: 65, count: Int(LogFile.trimAbove) + 1) + Data("\nerror: last\n".utf8)
            try long.write(to: log.url)
            log.trim()
            let size = try Data(contentsOf: log.url).count
            expectEqual(size, Int(LogFile.trimTo))
            expectEqual(log.lastError, "last")
            log.trim()
            expectEqual(try Data(contentsOf: log.url).count, size)
        }
    },
    Test("a trimmed log goes on at its end") {
        try await withTemporaryDirectory { root in
            let log = LogFile(root.appendingPathComponent("serve.log"))
            try (Data(repeating: 65, count: Int(LogFile.trimAbove) + 1)).write(to: log.url)
            // As launchd opens it.
            let fd = open(log.url.path, O_WRONLY | O_APPEND)
            defer { close(fd) }
            log.trim()
            _ = "more".withCString { write(fd, $0, 4) }
            expectEqual(try Data(contentsOf: log.url).count, Int(LogFile.trimTo) + 4)
        }
    },
    Test("the reason in a log") {
        expectEqual(LogFile.lastError(in: ""), nil)
        expectEqual(LogFile.lastError(in: "ticket serve · all · http://127.0.0.1:1\nregistry: none\n"), nil)
        expectEqual(
            LogFile.lastError(in: "error: one\nerror: port 7878 is already in use on 127.0.0.1\nticket serve stopped\n"),
            "port 7878 is already in use on 127.0.0.1")
        expectEqual(LogFile.lastError(in: "error: a\u{1B}[31mb\u{7}\n"), "a[31mb")
        expect(LogFile.lastError(in: "thread 'main' (1) panicked at x.rs:1\nboom")?.contains("panicked") == true)
        expect((LogFile.lastError(in: "error: " + String(repeating: "x", count: 900))?.count ?? 0) <= 160)
    },
    Test("settings") {
        try await withTemporaryDirectory { root in
            let store = FileSettingsStore(file: root.appendingPathComponent("s/settings.plist"), defaultPort: 17000)
            expectEqual(store.load(), Settings(port: 17000))
            var settings = Settings(stopOnQuit: true, port: 8000, binaryPath: "/a/ticket")
            try store.save(settings)
            expectEqual(store.load(), settings)
            settings.binaryPath = nil
            try store.save(settings)
            expectEqual(store.load(), settings)
        }
        for (values, want) in [
            ([:], Settings()),
            (["port": 0], Settings()), (["port": 70000], Settings()), (["port": "x"], Settings()),
            (["port": 80], Settings(port: 80)),
            (["binaryPath": "ticket"], Settings()),
            (["stopServerWhenQuitting": "yes"], Settings()),
            (["serverEnvironment": ["A": "b"]], Settings(serverEnvironment: ["A": "b"])),
            (["serverEnvironment": ["A": 1]], Settings()),
        ] as [([String: Any], Settings)] {
            expectEqual(SettingsCoding.decode(values, defaultPort: 7878), want, "\(values)")
        }
        expectEqual(Settings.port(fromText: " 7878 "), 7878)
        for text in ["", "0", "65536", "-1", "7878x", "7.8"] { expectEqual(Settings.port(fromText: text), nil) }
    },
    Test("one instance per world") {
        try await withTemporaryDirectory { root in
            let file = root.appendingPathComponent("x/menubar.lock")
            let first = InstanceLock.acquire(file)
            expect(first != nil)
            expect(InstanceLock.acquire(file) == nil)
            expect(InstanceLock.acquire(root.appendingPathComponent("y/menubar.lock")) != nil)
            first?.release()
            expect(InstanceLock.acquire(file) != nil)
        }
    },
    Test("finding and checking ticket") {
        expectEqual(
            Binary.candidates(home: URL(fileURLWithPath: "/Users/x")).first, "/Users/x/.cargo/bin/ticket")
        try await withTemporaryDirectory { root in
            func script(_ name: String, _ body: String, mode: Int = 0o755) throws -> String {
                let file = root.appendingPathComponent(name)
                try Data("#!/bin/sh\n\(body)\n".utf8).write(to: file)
                try FileManager.default.setAttributes([.posixPermissions: mode], ofItemAtPath: file.path)
                return file.path
            }
            let good = try script("good", "echo ticket 0.1.0; echo 'storage schema: 21'")
            let other = try script("other", "echo ticket master 3000")
            let fails = try script("fails", "echo 'error: no' >&2; exit 1")
            let plain = try script("plain", "echo ticket 0.1.0", mode: 0o644)
            let problem = await Binary.problem(at: good)
            expectEqual(problem, nil)
            for (path, part) in [
                (other, "another program"), (fails, "error: no"), (plain, "not a program"),
                (root.path, "no file"), ("/nonexistent", "no file"), ("ticket", "absolute"),
            ] {
                let problem = await Binary.problem(at: path) ?? "fine"
                expect(problem.contains(part), problem)
            }
        }
        expectEqual(Binary.problem(path: "/x", result: ProcessResult(status: 0, timedOut: true)), "/x did not answer `version`")
        expectEqual(Binary.observe(path: nil, system: SystemProbe()), .missing(nil))
        expectEqual(Binary.observe(path: "/bin/echo", system: SystemProbe()), .found("/bin/echo"))
        expectEqual(Binary.observe(path: "/etc/hosts", system: SystemProbe()), .missing("/etc/hosts"))
    },
]

let configTests: [Test] = [
    Test("the standard configuration") {
        let config = try AppConfig.resolve(environment: ["HOME": "/x", "TICKET_ACTOR": "a"], home: URL(fileURLWithPath: "/Users/x"))
        expectEqual(config.label, "dev.ticket.serve")
        expectEqual(config.loginPlist.path, "/Users/x/Library/LaunchAgents/dev.ticket.serve.plist")
        expectEqual(config.supportPlist.path, "/Users/x/Library/Application Support/dev.ticket.menubar/dev.ticket.serve.plist")
        expectEqual(config.logFile.path, "/Users/x/Library/Logs/ticket/serve.log")
        expect(!config.isHermetic)
    },
    Test("the override is complete or refused") {
        let whole = [
            "TICKET_MENUBAR_LABEL": "dev.ticket.menubar.test.x", "TICKET_MENUBAR_PORT": "17000",
            "TICKET_MENUBAR_SUPPORT_DIR": "/t/support", "TICKET_MENUBAR_LAUNCH_AGENTS_DIR": "/t/agents",
            "TICKET_MENUBAR_LOG_DIR": "/t/logs", "TICKET_MENUBAR_DEFAULTS": "/t/settings.plist",
            "TICKET_MENUBAR_SERVER_ENV": #"{"HOME":"/t/home","TICKET_REGISTRY":"/t/reg"}"#,
        ]
        let home = URL(fileURLWithPath: "/Users/x")
        let config = try AppConfig.resolve(environment: whole, home: home)
        expect(config.isHermetic)
        for path in [
            config.loginPlist.path, config.supportPlist.path, config.logFile.path, config.lockFile.path,
            config.settingsFile?.path ?? "", config.home.path,
        ] {
            expect(path.hasPrefix("/t/"), path)
        }
        for key in whole.keys {
            var partial = whole
            partial[key] = nil
            expect((try? AppConfig.resolve(environment: partial, home: home)) == nil, "without \(key)")
            partial[key] = ""
            expect((try? AppConfig.resolve(environment: partial, home: home)) == nil, "empty \(key)")
        }
        for (key, value) in [
            ("LABEL", "dev.ticket.serve"), ("LABEL", "a/b"), ("LABEL", "../x"), ("PORT", "0"), ("PORT", "x"),
            ("SUPPORT_DIR", "rel"), ("SERVER_ENV", "{}"), ("SERVER_ENV", "x"), ("SERVER_ENV", #"{"HOME":"/h"}"#),
            ("TYPO", "x"),
        ] {
            var bad = whole
            bad["TICKET_MENUBAR_\(key)"] = value
            expect((try? AppConfig.resolve(environment: bad, home: home)) == nil, "\(key)=\(value)")
        }
    },
]
