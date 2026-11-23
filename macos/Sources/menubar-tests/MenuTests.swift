import Foundation

@testable import Core

func state(
    _ state: ServerState, _ inbox: InboxState = .unknown, binary: BinaryObservation = .found(ticket)
) -> Snapshot {
    Snapshot(state: state, inbox: inbox, startsAtLogin: false, binary: binary)
}

func menu(_ snapshot: Snapshot, stopOnQuit: Bool = false) -> MenuModel {
    MenuModel(snapshot, stopOnQuit: stopOnQuit)
}

func titles(_ model: MenuModel) -> [String] { model.sections.flatMap { $0.items.map(\.title) } }
func titles(_ model: MenuModel, _ section: String) -> [String] {
    model.sections.first { $0.id == section }?.items.map(\.title) ?? []
}
func urls(_ model: MenuModel) -> [String] {
    model.sections.flatMap(\.items).compactMap {
        if case .action(_, .open(let url), _) = $0.kind { return url.absoluteString }
        return nil
    }
}

func inbox(_ count: Int, project: String = "AAA") -> Inbox {
    Inbox(
        projects: [.init(code: project, open: 5, doing: 2, toDecide: count)],
        questions: (0..<count).map { .init(project: project, id: "q-\($0)", text: "Question \($0)") })
}

func known(_ inbox: Inbox, problem: String? = nil) -> InboxState { .known(inbox, problem: problem) }

let menuTests: [Test] = [
    Test("icon, badge, tooltip and label of every state") {
        let table: [(Snapshot, StatusIcon, String?, String)] = [
            (state(own()), .running, nil, "Ticket: running"),
            (state(own(), known(inbox(3))), .running, "3", "Ticket: running · 3 questions to decide"),
            (state(own(), known(inbox(1))), .running, "1", "Ticket: running · 1 question to decide"),
            (state(own(stale: true)), .stale, nil, "Ticket: running · newer version installed"),
            (state(own(stale: true), known(inbox(2))), .stale, "2", "Ticket: running · newer version installed · 2 questions to decide"),
            (state(elsewhere(), known(inbox(2))), .running, "2", "Ticket: running, started elsewhere · 2 questions to decide"),
            (state(own(answers: false)), .running, nil, "Ticket: running, not answering"),
            (state(starting), .busy, nil, "Ticket: starting"),
            (state(recovering), .busy, nil, "Ticket: restarting after a crash"),
            (state(.stopping(restarting: false)), .busy, nil, "Ticket: stopping"),
            (state(.stopping(restarting: true)), .busy, nil, "Ticket: restarting"),
            (state(.unknown), .busy, nil, "Ticket: checking"),
            (state(.stopped), .stopped, nil, "Ticket: stopped"),
            (state(portTaken), .failed, nil, "Ticket: failed · Port 7878 is in use by another program"),
        ]
        for (snapshot, icon, badge, tooltip) in table {
            let appearance = StatusAppearance(snapshot)
            expectEqual(appearance.icon, icon, "\(snapshot.state)")
            expectEqual(appearance.badge, badge, "\(snapshot.state)")
            expectEqual(appearance.tooltip, tooltip)
            expect(appearance.accessibilityLabel.hasPrefix("Ticket server"), appearance.accessibilityLabel)
        }
        let labels = Set(table.map { StatusAppearance($0.0).accessibilityLabel })
        expectEqual(labels.count, table.count, "every state is told apart by words")
    },
    Test("the badge is capped, and absent while the server is down") {
        expectEqual(StatusAppearance(state(own(), known(inbox(99)))).badge, "99")
        expectEqual(StatusAppearance(state(own(), known(inbox(100)))).badge, "99+")
        for down in [ServerState.stopped, starting, .stopping(restarting: false), portTaken, .unknown] {
            expectEqual(StatusAppearance(state(down, known(inbox(5)))).badge, nil)
        }
        for none in [InboxState.unknown, .unsupported, .unavailable("x"), known(inbox(0))] {
            expectEqual(StatusAppearance(state(own(), none)).badge, nil)
        }
        expectEqual(StatusAppearance(state(own(), known(inbox(4), problem: "HTTP 500"))).badge, "4")
    },
    Test("every icon is bundled") {
        let resources = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Resources")
        for icon in StatusIcon.allCases {
            let svg = try String(contentsOf: resources.appendingPathComponent("\(icon.rawValue).svg"), encoding: .utf8)
            expect(svg.contains("viewBox=\"0 0 18 18\""), icon.rawValue)
        }
    },
    Test("stopped: Start comes first") {
        expectEqual(titles(menu(state(.stopped))), ["Server stopped", "Start server", "Settings…", "Quit"])
        expectEqual(menu(state(.stopped)).sections[0].items[1].kind, .action("Start server", .start, shortcut: "s"))
    },
    Test("the server actions each state allows") {
        func actions(_ s: ServerState) -> [MenuAction] {
            menu(state(s)).sections[0].items.compactMap {
                if case .action(_, let action, _) = $0.kind { return action }
                return nil
            }
        }
        expectEqual(actions(.unknown), [])
        expectEqual(actions(starting), [.stop])
        expectEqual(actions(recovering), [.stop])
        expectEqual(actions(.stopping(restarting: false)), [])
        expectEqual(actions(.stopping(restarting: true)), [.stop])
        expectEqual(actions(own()), [.stop, .restart])
        expectEqual(actions(own(stale: true)), [.restart, .stop, .restart])
        expectEqual(actions(own(changed: true)), [.restart, .stop, .restart])
        expectEqual(actions(elsewhere()), [])
        expectEqual(actions(portTaken), [.start, .showLog])
        expectEqual(actions(.failed(.stopFailed("x"))), [.start, .stop, .showLog])
        // What the menu offers is what the machine accepts.
        for s in [own(), own(stale: true)] { expectEqual(actions(s).contains(.start), false) }
    },
    Test("what the status line says") {
        expectEqual(titles(menu(state(own())))[0], "Server running on port 7878")
        expectEqual(titles(menu(state(elsewhere())))[0], "Server running on port 7878, started elsewhere")
        expectEqual(titles(menu(state(own(answers: false))))[0], "Server not answering on port 7878")
        expectEqual(titles(menu(state(portTaken)))[1], "Port 7878 is in use by another program")
        expect(titles(menu(state(own(stale: true)))).contains("Newer ticket installed — Restart"))
        expect(titles(menu(state(own(changed: true)))).contains("Settings changed — Restart to apply"))
    },
    Test("failure reasons") {
        let table: [(Failure, String)] = [
            (.portInUse(port: 1), "Port 1 is in use by another program"),
            (.binaryMissing(nil), "ticket was not found: choose it in Settings"),
            (.binaryMissing("/a/ticket"), "No ticket program at /a/ticket"),
            (.crashed(exit: .code(1), log: "bad registry", loop: false), "The server exited: bad registry"),
            (.crashed(exit: .code(1), log: nil, loop: true), "The server kept exiting with code 1"),
            (.crashed(exit: .code(78), log: nil, loop: false), "The server exited: launchd could not run it"),
            (.crashed(exit: .signal("Killed: 9"), log: nil, loop: true), "The server kept exiting (Killed: 9)"),
            (.crashed(exit: .neverExited, log: nil, loop: false), "The server exited"),
            (.startFailed("x"), "The server could not be started: x"),
            (.stopFailed("x"), "The server could not be stopped: x"),
        ]
        for (failure, reason) in table { expectEqual(failure.reason, reason) }
        let long = menu(state(.failed(.startFailed(String(repeating: "long ", count: 99)))))
        expect(titles(long)[1].count <= 90)
    },
    Test("Quit says what it does") {
        func quit(_ s: ServerState, _ stop: Bool) -> String? { titles(menu(state(s), stopOnQuit: stop)).last }
        expectEqual(quit(own(), false), "Quit (server keeps running)")
        expectEqual(quit(own(), true), "Quit and stop the server")
        expectEqual(quit(elsewhere(), true), "Quit (server keeps running)")
        expectEqual(quit(starting, true), "Quit and stop the server")
        expectEqual(quit(.stopped, true), "Quit")
        expectEqual(quit(portTaken, false), "Quit")
    },
    Test("questions by project, oldest first, with a cap") {
        let many = Inbox(
            projects: [
                .init(code: "BBB", open: 1, doing: 0, toDecide: 8),
                .init(code: "AAA", open: 2, doing: 1, toDecide: 8),
            ],
            questions: (0..<16).map {
                .init(project: $0 % 2 == 0 ? "AAA" : "BBB", id: "q-\($0)", text: "Question \($0)")
            })
        let model = menu(state(own(), known(many)))
        expectEqual(titles(model, "questions"), ["16 to decide"])
        expectEqual(titles(model, "questions-AAA"), [0, 2, 4, 6, 8].map { "Question \($0)" })
        expectEqual(titles(model, "questions-BBB"), [1, 3, 5, 7, 9].map { "Question \($0)" })
        let ids = model.sections.map(\.id)
        expectEqual(ids, ["server", "questions", "questions-BBB", "questions-AAA", "all", "projects", "app"])
        expectEqual(titles(model, "all"), ["and 6 more…", "All questions"])
        expectEqual(titles(model, "projects"), ["BBB — 1 open, 0 doing", "AAA — 2 open, 1 doing"])
    },
    Test("every item is named once") {
        let same = Inbox(
            projects: [.init(code: "AAA", toDecide: 1), .init(code: "BBB", toDecide: 1)],
            questions: [.init(project: "AAA", id: "q-1", text: "a"), .init(project: "BBB", id: "q-1", text: "b")])
        let model = menu(state(own(stale: true, changed: true), known(same, problem: "x")))
        let ids = model.sections.flatMap { $0.items.map(\.id) }
        expectEqual(Set(ids).count, ids.count, "\(ids)")
    },
    Test("links") {
        let model = menu(state(elsewhere(), known(inbox(1))))
        expectEqual(
            urls(model),
            ["http://127.0.0.1:7878/AAA/q/q-0", "http://127.0.0.1:7878/q", "http://127.0.0.1:7878/AAA"])
        expectEqual(ServerURL.picker(port: 80).absoluteString, "http://127.0.0.1:80/")
        expectEqual(ServerURL.api(port: 7878, path: "/api/health").absoluteString, "http://127.0.0.1:7878/api/health")
        expectEqual(
            ServerURL.question(port: 1, project: "a/b", id: "?x#y").absoluteString,
            "http://127.0.0.1:1/a%2Fb/q/%3Fx%23y")
    },
    Test("project lines") {
        let mixed = Inbox(projects: [
            .init(code: "AAA", open: 12, doing: 2, toDecide: 0), .init(code: "CCC", error: "is missing"),
        ])
        let model = menu(state(own(), known(mixed)))
        expectEqual(titles(model, "questions"), ["Nothing to decide"])
        expectEqual(titles(model, "projects"), ["AAA — 12 open, 2 doing", "CCC could not be read"])
        expectEqual(urls(model).last, "http://127.0.0.1:7878/q", "where the message is")
        let none = menu(state(own(), known(Inbox())))
        expectEqual(titles(none, "projects"), ["No projects yet"])
        let lots = menu(state(own(), known(Inbox(projects: (0..<20).map { .init(code: "P\($0)", open: 0, doing: 0, toDecide: 0) }))))
        expectEqual(titles(lots, "projects").count, 16)
        expectEqual(titles(lots, "projects").last, "and 5 more…")
    },
    Test("without questions to show") {
        expectEqual(titles(menu(state(own())), "questions"), ["Reading questions…"])
        expectEqual(titles(menu(state(own(), .unsupported)), "questions"), ["Update ticket to see questions", "Open projects"])
        expectEqual(titles(menu(state(own(), .unavailable("HTTP 500"))), "questions"), ["Questions could not be read: HTTP 500", "All questions"])
        expectEqual(titles(menu(state(own(), known(inbox(0), problem: "gone"))), "questions"), ["Nothing to decide", "Not up to date: gone"])
        expect(!titles(menu(state(.stopped, known(inbox(3))))).contains { $0.contains("to decide") })
    },
    Test("question titles are one short line") {
        expectEqual(MenuModel.line("  a\n\tb  "), "a b")
        expectEqual(MenuModel.line("\n"), "(no text)")
        expectEqual(MenuModel.line(String(repeating: "x", count: 200)).count, 60)
        expect(MenuModel.line(String(repeating: "👩‍👩‍👧 ", count: 200)).count <= 60)
    },
]
