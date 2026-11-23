import Foundation

@testable import Core

let agent0 = LaunchAgent(
    label: "dev.ticket.menubar.test.unit", binaryPath: "/Users/x/.cargo/bin/ticket", port: 7878,
    logFile: URL(fileURLWithPath: "/Users/x/Library/Logs/ticket/serve.log"))

func decodePlist(_ agent: LaunchAgent) throws -> [String: Any] {
    let plist = try PropertyListSerialization.propertyList(from: agent.propertyList(), format: nil)
    return plist as? [String: Any] ?? [:]
}

func printed(_ text: String, _ status: Int32 = 0) -> JobObservation {
    LaunchctlOutput.job(ProcessResult(status: status, output: text))
}

let launchdTests: [Test] = [
    Test("the property list") {
        let plist = try decodePlist(agent0)
        expectEqual(plist["Label"] as? String, "dev.ticket.menubar.test.unit")
        expectEqual(
            plist["ProgramArguments"] as? [String],
            ["/Users/x/.cargo/bin/ticket", "serve", "--no-open", "--port", "7878"])
        expectEqual(plist["WorkingDirectory"] as? String, "/")
        expectEqual((plist["KeepAlive"] as? [String: Bool]) ?? [:], ["SuccessfulExit": false])
        expectEqual(plist["RunAtLoad"] as? Bool, nil, "implied, and not the login switch")
        expectEqual(plist["StandardOutPath"] as? String, "/Users/x/Library/Logs/ticket/serve.log")
        expectEqual(plist["StandardErrorPath"] as? String, "/Users/x/Library/Logs/ticket/serve.log")
        let environment = plist["EnvironmentVariables"] as? [String: String] ?? [:]
        expectEqual(environment.keys.sorted(), ["PATH"], "no actor, no project, no HOME")
        expect(environment["PATH"]?.hasSuffix("/usr/bin:/bin:/usr/sbin:/sbin") == true)
    },
    Test("extra environment never scopes the server") {
        var agent = agent0
        agent.environment = ["TICKET_PROJECT": "X", "TICKET_WORKTREE": "local", "TICKET_ACTOR": "Ada"]
        let environment = try decodePlist(agent)["EnvironmentVariables"] as? [String: String] ?? [:]
        expectEqual(environment["TICKET_ACTOR"], "Ada")
        expectEqual(environment["TICKET_PROJECT"], nil)
        expectEqual(environment["TICKET_WORKTREE"], nil)
        agent.removedVariables = ["TICKET_PROJECT"]
        expectEqual(
            agent.arguments,
            ["/usr/bin/env", "-u", "TICKET_PROJECT", "/Users/x/.cargo/bin/ticket", "serve", "--no-open", "--port", "7878"])
    },
    Test("odd paths survive the property list") {
        var agent = agent0
        agent.binaryPath = "/Users/x & <y>/\"q\" 'z' ü/ticket"
        expectEqual((try decodePlist(agent)["ProgramArguments"] as? [String])?.first, agent.binaryPath)
    },
    Test("print: running") {
        guard case .loaded(let info) = printed(Fixture.printRunning) else { return expect(false) }
        expectEqual(info.pid, 78271)
        expectEqual(info.runs, 1)
        expectEqual(info.lastExit, .neverExited)
        expectEqual(info.port, 17952)
        expectEqual(info.binaryPath, "/Users/x/.cargo/bin/ticket")
        expectEqual(info.arguments.count, 5)
    },
    Test("print: killed, waiting for the restart") {
        guard case .loaded(let info) = printed(Fixture.printKilled) else { return expect(false) }
        expectEqual(info.pid, nil)
        expectEqual(info.lastExit, .signal("Killed: 9"))
        expect(info.lastExit.isFailure)
    },
    Test("print: the ways an exit is written") {
        func exit(_ line: String) -> ExitStatus? {
            printed("gui/501/x = {\n\tstate = not running\n\truns = 3\n\t\(line)\n}\n").info?.lastExit
        }
        expectEqual(exit("last exit code = 0"), .code(0))
        expectEqual(exit("last exit code = 1"), .code(1))
        expectEqual(exit("last exit code = 78: EX_CONFIG"), .code(78))
        expectEqual(exit("last exit code = (never exited)"), .neverExited)
        expectEqual(exit("last terminating signal = Terminated: 15"), .signal("Terminated: 15"))
        expectEqual(exit("nothing = here"), .neverExited)
    },
    Test("print: nested blocks and argument text are not fields") {
        let info = printed(
            "x = {\n\tstate = running\n\targuments = {\n\t\t/a b/ticket\n\t\tpid = 3\n\t}\n\tother = {\n\t\tpid = 4\n\t\tstate = x\n\t}\n\tpid = 5\n\truns = 2\n}\n"
        ).info
        expectEqual(info?.pid, 5)
        expectEqual(info?.arguments, ["/a b/ticket", "pid = 3"])
        expectEqual(info?.port, nil)
    },
    Test("print: not loaded, refused, unreadable") {
        expectEqual(printed(Fixture.printMissing, 113), .notLoaded)
        for (text, status) in [("", Int32(0)), ("garbage", 0), ("", 1), ("", -1)] {
            guard case .unknown = printed(text, status) else {
                return expect(false, "\(text) \(status)")
            }
        }
        guard case .unknown = LaunchctlOutput.job(ProcessResult(status: 0, timedOut: true)) else {
            return expect(false)
        }
    },
    Test("bootout: already out is not an error") {
        for status: Int32 in [0, 3, 36, 113] {
            expectEqual(LaunchctlOutput.bootoutError(ProcessResult(status: status, errors: "Boot-out failed")), nil)
        }
        expectEqual(
            LaunchctlOutput.bootoutError(
                ProcessResult(status: 5, errors: "Boot-out failed: 5: Input/output error\nTry re-running the command as root for richer errors.\n")),
            "Boot-out failed: 5: Input/output error")
    },
    Test("a job's port and binary behind env") {
        var agent = agent0
        agent.removedVariables = LaunchAgent.scopedVariables
        let info = JobInfo(arguments: agent.arguments)
        expectEqual(info.binaryPath, agent0.binaryPath)
        expectEqual(info.port, 7878)
        expectEqual(JobInfo(arguments: ["a", "--port"]).port, nil)
        expectEqual(JobInfo(arguments: ["a", "--port", "x"]).port, nil)
        expectEqual(JobInfo(arguments: ["/usr/bin/env", "-u"]).binaryPath, nil)
        expectEqual(JobInfo().binaryPath, nil)
    },
    Test("staleness") {
        func file(_ inode: UInt64, _ modified: TimeInterval, size: Int64 = 10) -> FileIdentity {
            FileIdentity(device: 1, inode: inode, size: size, modified: modified)
        }
        func stale(_ image: FileIdentity?, _ installed: FileIdentity?) -> Bool {
            Staleness.isStale(
                process: ProcessIdentity(started: 100, image: image), installed: installed)
        }
        expect(!stale(file(1, 50), file(1, 50)), "the same file")
        expect(stale(file(1, 150), file(1, 150)), "overwritten in place")
        expect(stale(file(1, 50), file(2, 150)), "replaced by a newer one")
        expect(stale(file(1, 50), file(2, 80)), "replaced by one built before the start")
        expect(stale(file(1, 50), file(2, 50, size: 11)))
        expect(!stale(file(1, 50), file(2, 50)), "the same build again")
        expect(stale(nil, file(1, 101)))
        expect(!stale(nil, file(1, 99)))
        expect(!stale(file(1, 50), nil), "mid-install")
        expect(!Staleness.isStale(process: nil, installed: file(1, 50)))
    },
    Test("staleness of a real process") {
        try await withTemporaryDirectory { directory in
            let program = directory.appendingPathComponent("sleeper").path
            guard let own = Bundle.main.executablePath else { return expect(false) }
            try FileManager.default.copyItem(atPath: own, toPath: program)
            let child = Child(program, ["hold"])
            try child.process.run()
            defer { child.end() }
            let pid = child.pid
            let probe = SystemProbe()
            _ = await eventually { probe.process(pid)?.image != nil }
            expectEqual(probe.process(pid)?.image, probe.file(program))
            expect(abs((probe.process(pid)?.started ?? 0) - Date().timeIntervalSince1970) < 10)
            expect(!Staleness.isStale(process: probe.process(pid), installed: probe.file(program)))
            let next = directory.appendingPathComponent("next").path
            try FileManager.default.copyItem(atPath: own, toPath: next)
            guard rename(next, program) == 0 else { return expect(false, "rename") }
            // The copy has the first one's times: the same build again.
            expect(!Staleness.isStale(process: probe.process(pid), installed: probe.file(program)))
            try FileManager.default.setAttributes(
                [.modificationDate: Date(timeIntervalSinceNow: -60)], ofItemAtPath: program)
            expect(Staleness.isStale(process: probe.process(pid), installed: probe.file(program)))
            expect(probe.isAlive(pid))
            expect(!probe.listens(pid, port: 7878))
        }
    },
    Test("a process that is gone") {
        let probe = SystemProbe()
        for pid: Int32 in [0, -1, 2_000_000_000] {
            expect(!probe.isAlive(pid))
            expect(!probe.listens(pid, port: 1))
            expectEqual(probe.process(pid), nil)
        }
        expectEqual(probe.file("/nonexistent"), nil)
        expectEqual(probe.file("/usr"), nil, "a directory is not a program")
    },
    Test("running programs") {
        let echo = await ProcessRunner.run("/bin/echo", ["a b", "$HOME", "`id`"], timeout: 5)
        expectEqual(echo.output, "a b $HOME `id`\n", "no shell")
        expectEqual(echo.status, 0)
        let cwd = await ProcessRunner.run("/bin/pwd", [], timeout: 5)
        expectEqual(cwd.output, "/\n")
        let fails = await ProcessRunner.run("/usr/bin/false", [], timeout: 5)
        expectEqual(fails.status, 1)
        expectEqual(fails.message, "exit code 1")
        let missing = await ProcessRunner.run("/nonexistent", [], timeout: 5)
        expect(missing.status != 0 && !missing.message.isEmpty)
        let env = await ProcessRunner.run("/usr/bin/env", [], environment: ["A": "b"], timeout: 5)
        expectEqual(env.output, "A=b\n")
        let big = await ProcessRunner.run("/usr/bin/head", ["-c", "3000000", "/dev/zero"], timeout: 20)
        expectEqual(big.output.utf8.count, ProcessRunner.outputLimit)
        let start = Date()
        let slow = await ProcessRunner.run("/bin/sleep", ["30"], timeout: 0.3)
        expect(slow.timedOut)
        expect(Date().timeIntervalSince(start) < 5)
    },
]
