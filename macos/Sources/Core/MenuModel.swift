import Foundation

public enum MenuAction: Sendable, Equatable {
    case start
    case stop
    case restart
    case open(URL)
    case showLog
    case settings
    case quit
}

public struct MenuItem: Sendable, Equatable, Identifiable {
    public enum Kind: Sendable, Equatable {
        case text(String)
        case action(String, MenuAction, shortcut: Character?)
    }

    public var id: String
    public var kind: Kind

    public var title: String {
        switch kind {
        case .text(let title), .action(let title, _, _): return title
        }
    }
}

/// A run of items between separators, with a heading when it has one.
public struct MenuSection: Sendable, Equatable, Identifiable {
    public var id: String
    public var title: String?
    public var items: [MenuItem]
}

/// The menu as data, from what is known.
public struct MenuModel: Sendable, Equatable {
    static let questionLimit = 10
    static let projectLimit = 15
    static let titleLimit = 60

    public var sections: [MenuSection]

    public init(_ snapshot: Snapshot, stopOnQuit: Bool) {
        var sections = [Self.server(snapshot.state)]
        if let running = snapshot.state.running {
            sections += Self.inbox(snapshot.inbox, port: running.port)
        }
        sections.append(
            MenuSection(
                id: "app", title: nil,
                items: [
                    .action("settings", "Settings…", .settings, ","),
                    .action("quit", Self.quitTitle(snapshot.state, stopOnQuit: stopOnQuit), .quit, "q"),
                ]))
        self.sections = sections
    }

    // MARK: - The server

    static func statusLine(_ state: ServerState) -> String {
        switch state {
        case .unknown: return "Checking…"
        case .stopped: return "Server stopped"
        case .starting(recovering: false): return "Server starting…"
        case .starting(recovering: true): return "Server restarting after a crash…"
        case .stopping(restarting: false): return "Server stopping…"
        case .stopping(restarting: true): return "Server restarting…"
        case .failed: return "Server failed"
        case .running(let running):
            let what = running.answers ? "Server running" : "Server not answering"
            let where_ = "\(what) on port \(running.port)"
            return running.isOwn ? where_ : "\(where_), started elsewhere"
        }
    }

    private static func server(_ state: ServerState) -> MenuSection {
        var items: [MenuItem] = [.text("status", statusLine(state))]
        let stop = MenuItem.action("stop", "Stop server", .stop)
        switch state {
        case .unknown, .stopping(restarting: false): break
        case .stopped:
            items.append(.action("start", "Start server", .start, "s"))
        case .starting, .stopping(restarting: true):
            items.append(stop)
        case .running(let running):
            guard running.isOwn else { break }
            if running.stale {
                items.append(.action("stale", "Newer ticket installed — Restart", .restart))
            }
            if running.settingsChanged {
                items.append(.action("changed", "Settings changed — Restart to apply", .restart))
            }
            items.append(stop)
            items.append(.action("restart", "Restart server", .restart, "r"))
        case .failed(let failure):
            items.append(.text("reason", failure.reason.truncated(to: 90)))
            items.append(.action("start", "Start server", .start, "s"))
            if case .stopFailed = failure { items.append(stop) }
            items.append(.action("log", "Show log", .showLog))
        }
        return MenuSection(id: "server", title: nil, items: items)
    }

    static func quitTitle(_ state: ServerState, stopOnQuit: Bool) -> String {
        switch state {
        case .running(let running):
            return stopOnQuit && running.isOwn ? "Quit and stop the server" : "Quit (server keeps running)"
        case .starting, .stopping(restarting: true):
            return stopOnQuit ? "Quit and stop the server" : "Quit (server keeps running)"
        case .unknown, .stopped, .stopping(restarting: false), .failed:
            return "Quit"
        }
    }

    // MARK: - Questions and projects

    private static func inbox(_ state: InboxState, port: Int) -> [MenuSection] {
        let all = MenuItem.action(
            "all-questions", "All questions", .open(ServerURL.inbox(port: port)), "o")
        switch state {
        case .unknown:
            return [MenuSection(id: "questions", title: nil, items: [.text("loading", "Reading questions…")])]
        case .unsupported:
            return [
                MenuSection(
                    id: "questions", title: nil,
                    items: [
                        .text("unsupported", "Update ticket to see questions"),
                        .action("open", "Open projects", .open(ServerURL.picker(port: port))),
                    ])
            ]
        case .unavailable(let problem):
            return [
                MenuSection(
                    id: "questions", title: nil,
                    items: [.text("problem", "Questions could not be read: \(problem)".truncated(to: 90)), all])
            ]
        case .known(let inbox, let problem):
            return questions(inbox, problem: problem, all: all, port: port)
                + [projects(inbox, port: port)]
        }
    }

    private static func questions(
        _ inbox: Inbox, problem: String?, all: MenuItem, port: Int
    ) -> [MenuSection] {
        let total = inbox.toDecide
        var head: [MenuItem] = [.text("to-decide", total == 0 ? "Nothing to decide" : "\(total) to decide")]
        if let problem {
            head.append(.text("problem", "Not up to date: \(problem)".truncated(to: 90)))
        }
        var sections = [MenuSection(id: "questions", title: nil, items: head)]
        // The oldest ones, whichever project they are in.
        let shown = inbox.questions.prefix(questionLimit)
        var codes = inbox.projects.map(\.code).filter { code in shown.contains { $0.project == code } }
        for question in shown where !codes.contains(question.project) { codes.append(question.project) }
        for code in codes {
            sections.append(
                MenuSection(
                    id: "questions-\(code)", title: code,
                    items: shown.filter { $0.project == code }.map { question in
                        .action(
                            "question-\(code)-\(question.id)", line(question.text),
                            .open(ServerURL.question(port: port, project: code, id: question.id)))
                    }))
        }
        var tail: [MenuItem] = []
        let more = max(total, inbox.questions.count) - shown.count
        if more > 0 {
            tail.append(.action("more", "and \(more) more…", .open(ServerURL.inbox(port: port))))
        }
        sections.append(MenuSection(id: "all", title: nil, items: tail + [all]))
        return sections
    }

    private static func projects(_ inbox: Inbox, port: Int) -> MenuSection {
        var items = inbox.projects.prefix(projectLimit).map { project -> MenuItem in
            let id = "project-\(project.code)"
            if project.error != nil {
                // The inbox page has the message.
                return .action(id, "\(project.code) could not be read", .open(ServerURL.inbox(port: port)))
            }
            let counts = "\(project.open ?? 0) open, \(project.doing ?? 0) doing"
            return .action(
                id, "\(project.code) — \(counts)",
                .open(ServerURL.board(port: port, project: project.code)))
        }
        let more = inbox.projects.count - items.count
        if inbox.projects.isEmpty {
            items.append(.action("picker", "No projects yet", .open(ServerURL.picker(port: port))))
        } else if more > 0 {
            items.append(
                .action("more-projects", "and \(more) more…", .open(ServerURL.picker(port: port))))
        }
        return MenuSection(id: "projects", title: "Projects", items: items)
    }

    /// A question as one menu line.
    static func line(_ text: String) -> String {
        let words = text.split { $0.isWhitespace || $0.isNewline }
        let plain = words.joined(separator: " ")
        return plain.isEmpty ? "(no text)" : plain.truncated(to: titleLimit)
    }
}

extension MenuItem {
    static func text(_ id: String, _ title: String) -> MenuItem { MenuItem(id: id, kind: .text(title)) }

    static func action(
        _ id: String, _ title: String, _ action: MenuAction, _ shortcut: Character? = nil
    ) -> MenuItem {
        MenuItem(id: id, kind: .action(title, action, shortcut: shortcut))
    }
}
