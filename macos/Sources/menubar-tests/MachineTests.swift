import Foundation

@testable import Core

/// Drives a machine the way the engine does: effects finish before the next
/// look, and time passes between looks.
struct Driver {
    var machine = Machine()
    var now: TimeInterval = 1000
    var effects: [Machine.Effect] = []

    /// What happened to the world's effects, `nil` for success.
    var bootstrapError: String?
    var bootoutError: String?

    @discardableResult
    mutating func look(_ observation: Observation, after seconds: TimeInterval = 1) -> [Machine.Effect] {
        now += seconds
        var look = observation
        look.now = now
        return settle(machine.handle(.observed(look, epoch: machine.epoch)))
    }

    @discardableResult
    mutating func tell(_ event: Machine.Event) -> [Machine.Effect] { settle(machine.handle(event)) }

    private mutating func settle(_ new: [Machine.Effect]) -> [Machine.Effect] {
        for effect in new {
            effects.append(effect)
            switch effect {
            case .bootstrap: _ = machine.handle(.bootstrapped(error: bootstrapError))
            case .bootout: _ = machine.handle(.bootedOut(error: bootoutError))
            }
        }
        return new
    }

    mutating func look(_ observation: Observation, times: Int) {
        for _ in 0..<times { look(observation) }
    }
}

let ticket = "/bin/ticket"
let arguments0 = [ticket, "serve", "--no-open", "--port", "7878"]

func job(_ pid: Int32?, runs: Int = 1, exit: ExitStatus = .neverExited, arguments: [String] = arguments0)
    -> JobObservation
{
    .loaded(JobInfo(pid: pid, runs: runs, lastExit: exit, arguments: arguments))
}

func look(
    _ job: JobObservation, listens: Bool = false, _ probe: Probe = .refused,
    binary: BinaryObservation = .found(ticket), alive: Bool = false, stale: Bool = false,
    log: String? = nil, wanted: Int? = nil
) -> Observation {
    Observation(
        job: job, jobListens: listens, probe: probe, port: 7878, wantedPort: wanted, binary: binary,
        stoppingAlive: alive, stale: stale, logError: log, now: 0)
}

let nothing = look(.notLoaded)
let foreign = look(.notLoaded, .ticket)
let taken = look(.notLoaded, .other("HTTP 404"))
let silent = look(.notLoaded, .silent)
let noBinary = look(.notLoaded, binary: .missing(ticket))
func up(_ pid: Int32 = 7, runs: Int = 1) -> Observation { look(job(pid, runs: runs), listens: true, .ticket) }
func booting(_ pid: Int32 = 7, runs: Int = 1) -> Observation { look(job(pid, runs: runs)) }
func waiting(runs: Int = 1, exit: ExitStatus = .code(1), log: String? = nil) -> Observation {
    look(job(nil, runs: runs, exit: exit), log: log)
}

func own(_ pid: Int32 = 7, answers: Bool = true, stale: Bool = false, changed: Bool = false) -> ServerState {
    .running(Running(owner: .own(pid: pid), port: 7878, answers: answers, stale: stale, settingsChanged: changed))
}
func elsewhere(answers: Bool = true) -> ServerState {
    .running(Running(owner: .foreign, port: 7878, answers: answers))
}
let starting = ServerState.starting(recovering: false)
let recovering = ServerState.starting(recovering: true)
let portTaken = ServerState.failed(.portInUse(port: 7878))

/// Bring a machine to a running own server.
func running(_ pid: Int32 = 7) -> Driver {
    var d = Driver()
    d.look(up(pid))
    d.effects = []
    return d
}

let machineTests: [Test] = [
    Test("the first look at each world") {
        let table: [(Observation, ServerState)] = [
            (nothing, .stopped),
            (foreign, elsewhere()),
            (taken, portTaken),
            (up(), own()),
            (booting(), starting),
            (waiting(), recovering),
            (look(job(nil, exit: .code(0))), .stopped),
            (look(job(nil, exit: .code(0)), .ticket), elsewhere()),
            (look(job(nil, exit: .code(0)), .other("x")), portTaken),
            (look(job(nil, exit: .neverExited)), starting),
            (look(job(nil, exit: .signal("Killed: 9"))), recovering),
            (look(job(7), listens: true, .silent), starting),
            (look(job(7), .ticket), starting),
            (look(job(nil, exit: .code(1)), .other("x")), starting),
            // Told twice, because these could be a passing moment.
            (silent, .unknown),
            (noBinary, .stopped),
            (look(.unknown("x"), .ticket), .unknown),
        ]
        for (seen, want) in table {
            var d = Driver()
            d.look(seen)
            expectEqual(d.machine.state, want, "\(seen)")
            expectEqual(d.effects, [], "opening the app changes nothing: \(seen)")
        }
    },
    Test("what one look does not settle, more do") {
        var d = Driver()
        d.look(silent, times: 2)
        expectEqual(d.machine.state, portTaken)
        d = Driver()
        d.look(noBinary, times: 2)
        expectEqual(d.machine.state, .failed(.binaryMissing(ticket)))
        d.look(nothing)
        expectEqual(d.machine.state, .stopped, "found again")
        d = Driver()
        d.look(look(.unknown("x"), .ticket), times: 2)
        expectEqual(d.machine.state, elsewhere(), "unprovable servers are not ours")
        d = Driver()
        d.look(look(.unknown("x")), times: 2)
        expectEqual(d.machine.state, .stopped)
    },
    Test("opening the app never starts a stopped server") {
        var d = Driver()
        d.look(nothing, times: 50)
        d.look(look(job(nil, exit: .code(0))), times: 50)
        expectEqual(d.effects, [])
        expectEqual(d.machine.state, .stopped)
    },
    Test("start") {
        var d = Driver()
        d.look(nothing)
        d.tell(.start)
        expectEqual(d.machine.state, starting)
        expectEqual(d.effects, [], "the port is looked at first")
        d.look(nothing)
        expectEqual(d.effects, [.bootstrap])
        d.look(look(job(nil, runs: 0)))
        d.look(booting())
        d.look(look(job(7), listens: true, .silent))
        expectEqual(d.machine.state, starting)
        d.look(up())
        expectEqual(d.machine.state, own())
        d.look(up(), times: 20)
        expectEqual(d.machine.state, own())
        expectEqual(d.effects, [.bootstrap])
    },
    Test("start finds the port taken, the binary gone, or a server there") {
        let table: [(Observation, ServerState)] = [
            (taken, portTaken),
            (silent, portTaken),
            (noBinary, .failed(.binaryMissing(ticket))),
            (look(.notLoaded, binary: .missing(nil)), .failed(.binaryMissing(nil))),
            (foreign, elsewhere()),
            (up(), own()),
        ]
        for (seen, want) in table {
            var d = Driver()
            d.look(nothing)
            d.tell(.start)
            d.look(seen)
            expectEqual(d.machine.state, want)
            expectEqual(d.effects, [], "\(seen)")
            expect(!d.machine.isUnsettled, "settled on \(want)")
        }
    },
    Test("launchd refuses to load it") {
        var d = Driver()
        d.look(nothing)
        d.bootstrapError = "Bootstrap failed: 5: Input/output error"
        d.tell(.start)
        d.look(nothing)
        let failed = ServerState.failed(.startFailed("Bootstrap failed: 5: Input/output error"))
        expectEqual(d.machine.state, failed)
        d.look(nothing, times: 10)
        expectEqual(d.machine.state, failed, "stands until the human acts")
        d.look(up())
        expectEqual(d.machine.state, own(), "or a server is up")
    },
    Test("a start whose server exits fails at once, unloaded, with the log's reason") {
        var d = Driver()
        d.look(nothing)
        d.tell(.start)
        d.look(nothing)
        d.look(booting())
        d.look(waiting(log: "registry is broken"))
        expectEqual(d.effects, [.bootstrap, .bootout])
        expectEqual(d.machine.state, .stopping(restarting: false))
        d.look(nothing)
        let failed = ServerState.failed(.crashed(exit: .code(1), log: "registry is broken", loop: false))
        expectEqual(d.machine.state, failed)
        d.look(nothing, times: 5)
        expectEqual(d.machine.state, failed)
        d.tell(.start)
        expectEqual(d.machine.state, starting)
    },
    Test("a launch that launchd could not run names the binary") {
        var d = Driver()
        d.look(nothing)
        d.tell(.start)
        d.look(nothing)
        d.look(look(job(nil, exit: .code(78)), binary: .missing(ticket)))
        d.look(noBinary)
        expectEqual(d.machine.state, .failed(.binaryMissing(ticket)))
    },
    Test("someone takes the port between the check and the bind") {
        for (other, want) in [(foreign, elsewhere()), (taken, portTaken)] {
            var d = Driver()
            d.look(nothing)
            d.tell(.start)
            d.look(nothing)
            d.look(look(job(nil, exit: .code(1)), other.probe))
            d.look(look(job(nil, exit: .code(1)), other.probe))
            expectEqual(d.effects, [.bootstrap, .bootout], "launchd must not retry for ever")
            d.look(other)
            expectEqual(d.machine.state, want)
        }
    },
    Test("stop waits for the process, not for bootout") {
        var d = running()
        d.tell(.stop)
        expectEqual(d.effects, [.bootout])
        expectEqual(d.machine.state, .stopping(restarting: false))
        expectEqual(d.machine.stoppingPid, 7)
        d.look(up())
        d.look(look(.notLoaded, .refused, alive: true))
        expectEqual(d.machine.state, .stopping(restarting: false))
        d.look(nothing)
        expectEqual(d.machine.state, .stopped)
        expectEqual(d.effects, [.bootout])
    },
    Test("stop tells a dying server from one started elsewhere") {
        var d = running()
        d.tell(.stop)
        d.look(look(.notLoaded, .ticket, alive: true))
        expectEqual(d.machine.state, .stopping(restarting: false))
        d.look(foreign)
        expectEqual(d.machine.state, elsewhere())
        d.tell(.stop)
        d.tell(.restart)
        expectEqual(d.effects, [.bootout], "which is never stopped")
    },
    Test("stop gives up with a reason") {
        var d = running()
        d.bootoutError = "Boot-out failed: 1: Operation not permitted"
        d.tell(.stop)
        for _ in 0..<60 { d.look(up()) }
        expectEqual(d.effects.filter { $0 == .bootout }.count, Machine.bootoutLimit)
        expectEqual(d.machine.state, own(), "it is still running")

        d = running()
        d.tell(.stop)
        for _ in 0..<60 { d.look(look(.notLoaded, alive: true)) }
        guard case .failed(.stopFailed) = d.machine.state else {
            return expect(false, "\(d.machine.state)")
        }
    },
    Test("restart is a stop and a start, with the new port checked") {
        var d = running()
        d.tell(.restart)
        expectEqual(d.machine.state, .stopping(restarting: true))
        d.look(look(.notLoaded, alive: true))
        d.look(nothing)
        expectEqual(d.machine.state, starting)
        expectEqual(d.effects, [.bootout])
        d.look(nothing)
        expectEqual(d.effects, [.bootout, .bootstrap])
        d.look(up(8))
        expectEqual(d.machine.state, own(8))

        d = running()
        d.tell(.restart)
        d.look(nothing)
        d.look(taken)
        expectEqual(d.machine.state, portTaken)
        expectEqual(d.effects, [.bootout])
    },
    Test("stop overrides a restart and a start") {
        var d = running()
        d.tell(.restart)
        d.tell(.stop)
        d.look(nothing, times: 5)
        expectEqual(d.machine.state, .stopped)
        expect(!d.effects.contains(.bootstrap), "\(d.effects)")

        d = Driver()
        d.look(nothing)
        d.tell(.start)
        d.look(nothing)
        d.tell(.stop)
        d.look(booting(), times: 2)
        d.look(nothing, times: 3)
        expectEqual(d.machine.state, .stopped)
    },
    Test("a look begun before a command is ignored") {
        var m = Machine()
        _ = m.handle(.observed(up(), epoch: m.epoch))
        let before = m.epoch
        _ = m.handle(.stop)
        expectEqual(m.handle(.observed(nothing, epoch: before)), [])
        expectEqual(m.state, .stopping(restarting: false))
    },
    Test("start replaces a job left loaded") {
        for left in [look(job(nil, exit: .code(0))), waiting(), look(job(nil, exit: .code(1)), .other("x"))] {
            var d = Driver()
            d.look(nothing)
            d.tell(.start)
            d.look(left)
            expectEqual(d.effects, [.bootout])
            d.look(nothing)
            d.look(nothing)
            expectEqual(d.effects, [.bootout, .bootstrap])
            d.look(up())
            expectEqual(d.machine.state, own())
        }
    },
    Test("a crash is restarted by launchd") {
        var d = running()
        d.look(waiting(exit: .signal("Killed: 9")))
        expectEqual(d.machine.state, recovering)
        d.look(waiting(exit: .signal("Killed: 9")), after: 9)
        d.look(look(job(8, runs: 2, exit: .signal("Killed: 9"))))
        expectEqual(d.machine.state, recovering)
        d.look(look(job(8, runs: 2, exit: .signal("Killed: 9")), listens: true, .ticket))
        expectEqual(d.machine.state, own(8))
        expectEqual(d.effects, [])
    },
    Test("a launch loop is ended with the reason") {
        var d = running()
        d.look(waiting(runs: 1, log: "old"))
        d.look(waiting(runs: 2, log: "port 7878 is already in use"), after: 10)
        d.look(waiting(runs: 3, log: "port 7878 is already in use"), after: 10)
        expectEqual(d.effects, [])
        d.look(waiting(runs: 4, log: "port 7878 is already in use"), after: 10)
        expectEqual(d.effects, [.bootout])
        d.look(nothing)
        expectEqual(
            d.machine.state,
            .failed(.crashed(exit: .code(1), log: "port 7878 is already in use", loop: true)))
    },
    Test("a launch loop is seen between looks, and while a launch is under way") {
        var d = running()
        d.look(waiting(runs: 9))
        expectEqual(d.effects, [.bootout])
        d = running()
        d.look(look(job(9, runs: 5, exit: .code(1))), times: 1)
        expectEqual(d.effects, [.bootout])
        d = running()
        d.look(look(job(9, runs: 4, exit: .code(1))), times: 5)
        expectEqual(d.effects, [], "the third launch may still work")
    },
    Test("adopting a job with old crashes is not a loop") {
        var d = Driver()
        d.look(waiting(runs: 40))
        expectEqual(d.effects, [])
        d.look(up(9, runs: 41))
        expectEqual(d.machine.state, own(9))
        d = Driver()
        d.look(waiting(runs: 40))
        d.look(waiting(runs: 41), after: 10)
        d.look(waiting(runs: 42), after: 10)
        expectEqual(d.effects, [.bootout], "but a loop seen happening is")
    },
    Test("a server that keeps crashing after it served") {
        func crashLoop(every seconds: TimeInterval) -> [Machine.Effect] {
            var d = running()
            for run in 2...12 where d.effects.isEmpty {
                d.look(waiting(runs: run - 1, exit: .signal("Abort trap: 6")), after: seconds / 2)
                if d.effects.isEmpty { d.look(up(Int32(run), runs: run), after: seconds / 2) }
            }
            return d.effects
        }
        expectEqual(crashLoop(every: 12), [.bootout])
        expectEqual(crashLoop(every: 200), [], "now and then is not a loop")
    },
    Test("our job against someone else's port is unloaded, once confirmed") {
        let blocked = look(job(nil, runs: 4, exit: .code(1)), .ticket)
        var d = Driver()
        d.look(blocked)
        expectEqual(d.effects, [])
        d.look(blocked)
        expectEqual(d.effects, [.bootout])
        d.look(foreign)
        expectEqual(d.machine.state, elsewhere())
        d.look(foreign, times: 20)
        expectEqual(d.effects, [.bootout])

        d = running()
        d.look(look(job(7), .ticket))
        d.look(up())
        d.look(look(job(7), .ticket))
        expectEqual(d.effects, [], "one odd look changes nothing")
        expectEqual(d.machine.state, own())
    },
    Test("a busy server does not flap") {
        var d = running()
        let busy = look(job(7), listens: true, .silent)
        d.look(busy)
        d.look(busy)
        expectEqual(d.machine.state, own())
        d.look(busy)
        expectEqual(d.machine.state, own(answers: false))
        d.look(up())
        expectEqual(d.machine.state, own())
        d.look(look(job(7), listens: true, .other("HTTP 500")))
        expectEqual(d.machine.state, own())
        // Closing down: no socket, process still there.
        d.look(booting())
        expectEqual(d.machine.state, own())
        d.look(look(job(nil, exit: .code(0))))
        expectEqual(d.machine.state, .stopped, "ended with SIGTERM by hand")
        expectEqual(d.effects, [])
    },
    Test("a foreign server comes and goes") {
        var d = Driver()
        d.look(foreign)
        d.look(taken)
        expectEqual(d.machine.state, elsewhere(), "one odd answer")
        d.look(foreign)
        d.look(taken, times: 2)
        expectEqual(d.machine.state, portTaken)
        d.look(foreign)
        d.look(silent, times: 2)
        expectEqual(d.machine.state, elsewhere())
        d.look(silent)
        expectEqual(d.machine.state, elsewhere(answers: false))
        d.look(foreign)
        expectEqual(d.machine.state, elsewhere())
        d.look(nothing)
        expectEqual(d.machine.state, .stopped, "refused is certain")
        for event in [Machine.Event.stop, .restart] { d.tell(event) }
        expectEqual(d.effects, [])
    },
    Test("a foreign server ignores every command") {
        var d = Driver()
        d.look(foreign)
        for event in [Machine.Event.start, .stop, .restart, .settingsChanged] {
            d.tell(event)
            d.look(foreign)
            expectEqual(d.machine.state, elsewhere())
        }
        expectEqual(d.effects, [])
    },
    Test("a port conflict clears when the port does") {
        var d = Driver()
        d.look(taken)
        d.look(nothing)
        expectEqual(d.machine.state, .stopped)
    },
    Test("our job disappears") {
        var d = running()
        d.look(nothing)
        expectEqual(d.machine.state, .stopped, "booted out by hand")
        d = running()
        d.look(foreign)
        expectEqual(d.machine.state, elsewhere())
    },
    Test("launchctl not answering keeps what is known") {
        var d = running()
        d.look(look(.unknown("no answer"), .ticket), times: 20)
        expectEqual(d.machine.state, own())
        d.look(look(.unknown("no answer"), .refused), times: 2)
        expectEqual(d.machine.state, .stopped, "the port says otherwise")
        d = Driver()
        d.look(nothing)
        d.tell(.start)
        d.look(look(.unknown("no answer")), times: 2)
        expectEqual(d.machine.state, starting)
        d.look(look(.unknown("no answer")))
        expectEqual(d.machine.state, .failed(.startFailed("no answer")))
        expectEqual(d.effects, [])
    },
    Test("stale and changed settings are told on a running own server") {
        var d = Driver()
        d.look(look(job(7), listens: true, .ticket, stale: true))
        expectEqual(d.machine.state, own(stale: true))
        d.look(look(job(7), listens: true, .ticket, wanted: 9000))
        expectEqual(d.machine.state, own(changed: true))
        d.look(look(job(7), listens: true, .ticket, binary: .found("/other/ticket")))
        expectEqual(d.machine.state, own(changed: true))
        d.look(look(job(7), listens: true, .ticket, binary: .missing(ticket)))
        expectEqual(d.machine.state, own(), "mid-install is not a change")
        d.look(foreign)
        d.look(look(.notLoaded, .ticket, stale: true))
        expectEqual(d.machine.state, elsewhere(), "no claim about another's server")
    },
    Test("stop failures are kept while there is nothing to show instead") {
        var d = running()
        d.tell(.stop)
        for _ in 0..<60 { d.look(look(.notLoaded, alive: true)) }
        d.look(nothing, times: 3)
        guard case .failed(.stopFailed) = d.machine.state else {
            return expect(false, "\(d.machine.state)")
        }
        d.tell(.start)
        d.look(nothing)
        expectEqual(d.effects.last, .bootstrap)
    },
]

/// Every combination of what can be seen.
let everyLook: [Observation] = {
    var jobs: [JobObservation] = [.notLoaded, .unknown("x")]
    for runs in [1, 2, 5] {
        for exit in [ExitStatus.neverExited, .code(0), .code(1), .code(78), .signal("Killed: 9")] {
            for pid in [nil, Int32(7), Int32(8)] { jobs.append(job(pid, runs: runs, exit: exit)) }
        }
    }
    var looks: [Observation] = []
    for job in jobs {
        for listens in [false, true] where !listens || job.info?.pid != nil {
            for probe in [Probe.ticket, .other("x"), .refused, .silent] {
                for binary in [BinaryObservation.found(ticket), .missing(ticket)] {
                    for alive in [false, true] {
                        looks.append(look(job, listens: listens, probe, binary: binary, alive: alive))
                    }
                }
            }
        }
    }
    return looks
}()

let machineInvariantTests: [Test] = [
    Test("random walks keep the promises") {
        for seed in 0..<400 {
            var random = Seeded(state: UInt64(seed))
            var d = Driver()
            var asked = false
            for _ in 0..<250 {
                d.bootstrapError = Int.random(in: 0..<8, using: &random) == 0 ? "no" : nil
                d.bootoutError = Int.random(in: 0..<8, using: &random) == 0 ? "no" : nil
                let before = d.machine.state
                let event = Int.random(in: 0..<10, using: &random)
                var new: [Machine.Effect]
                var seen: Observation?
                switch event {
                case 0:
                    new = d.tell(.start)
                    asked = true
                case 1: new = d.tell(.stop)
                case 2:
                    new = d.tell(.restart)
                    asked = true
                case 3: new = d.tell(.settingsChanged)
                default:
                    let choice = everyLook.randomElement(using: &random) ?? nothing
                    seen = choice
                    new = d.look(choice, after: TimeInterval.random(in: 0.5..<12, using: &random))
                }
                if new.contains(.bootstrap) {
                    expect(asked, "a bootstrap nobody asked for")
                    expect(
                        seen.map { $0.job == .notLoaded && $0.probe == .refused } ?? false,
                        "a bootstrap over something: \(String(describing: seen))")
                }
                if new.contains(.bootout) {
                    expect(new == [.bootout], "\(new)")
                    if case .running(let running) = before, running.owner == .foreign {
                        expect(seen?.job.info != nil, "a bootout for a foreign server")
                    }
                }
                if let seen, case .running(let running) = d.machine.state {
                    switch running.owner {
                    case .own(let pid) where before.running?.owner != running.owner:
                        expect(seen.jobListens && seen.job.info?.pid == pid, "own without the socket")
                    case .foreign where before.running?.owner != .foreign:
                        expect(seen.probe == .ticket, "foreign without an answer")
                    default: break
                    }
                }
            }
        }
    },
    Test("the same look again and again settles and stays") {
        var random = Seeded(state: 99)
        for observation in everyLook {
            for _ in 0..<6 {
                var d = Driver()
                for _ in 0..<Int.random(in: 0..<12, using: &random) {
                    switch Int.random(in: 0..<8, using: &random) {
                    case 0: d.tell(.start)
                    case 1: d.tell(.stop)
                    case 2: d.tell(.restart)
                    default: d.look(everyLook.randomElement(using: &random) ?? nothing)
                    }
                }
                // Long enough for every bounded wait to end.
                for _ in 0..<60 { d.look(observation, after: 5) }
                let state = d.machine.state
                let effects = d.effects.count
                for _ in 0..<12 {
                    d.look(observation, after: 5)
                    // A job launchd keeps failing to let go of is retried;
                    // no other world makes the state move by itself.
                    if observation.job.info == nil {
                        expectEqual(d.machine.state, state, "flaps in \(observation)")
                    }
                }
                if observation.job == .notLoaded, !observation.stoppingAlive {
                    expectEqual(d.effects.count, effects, "acts for ever in \(observation)")
                    expect(!d.machine.isUnsettled, "never settles in \(observation): \(state)")
                }
            }
        }
    },
    Test("from anywhere, a server that is up is shown and a free port ends in rest") {
        var random = Seeded(state: 7)
        for _ in 0..<3000 {
            var d = Driver()
            for _ in 0..<Int.random(in: 0..<25, using: &random) {
                switch Int.random(in: 0..<8, using: &random) {
                case 0: d.tell(.start)
                case 1: d.tell(.stop)
                case 2: d.tell(.restart)
                default: d.look(everyLook.randomElement(using: &random) ?? nothing)
                }
            }
            var free = d
            // A start under way bootstraps; the world then shows it up.
            for _ in 0..<8 { free.look(nothing, after: 5) }
            switch free.machine.state {
            case .stopped, .failed: break
            default: expect(false, "rests in \(free.machine.state)")
            }
            for _ in 0..<60 { d.look(foreign, after: 5) }
            expectEqual(d.machine.state, elsewhere())
            for _ in 0..<60 { d.look(up(50, runs: 1), after: 5) }
            expectEqual(d.machine.state, own(50))
        }
    },
]
