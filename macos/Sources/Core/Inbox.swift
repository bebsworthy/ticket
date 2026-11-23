import Foundation

/// `GET /api/questions`, as far as the menu needs it.
public struct Inbox: Sendable, Equatable {
    public struct Project: Sendable, Equatable {
        public var code: String
        /// `nil` beside an `error`.
        public var open: Int?
        public var doing: Int?
        public var toDecide: Int?
        public var error: String?

        public init(
            code: String, open: Int? = nil, doing: Int? = nil, toDecide: Int? = nil,
            error: String? = nil
        ) {
            self.code = code
            self.open = open
            self.doing = doing
            self.toDecide = toDecide
            self.error = error
        }
    }

    public struct Question: Sendable, Equatable {
        public var project: String
        public var id: String
        public var text: String

        public init(project: String, id: String, text: String) {
            self.project = project
            self.id = id
            self.text = text
        }
    }

    public var projects: [Project]
    /// Open and not flagged for clarification, oldest first.
    public var questions: [Question]

    public init(projects: [Project] = [], questions: [Question] = []) {
        self.projects = projects
        self.questions = questions
    }

    public var toDecide: Int { projects.reduce(0) { $0 + max(0, $1.toDecide ?? 0) } }
}

/// The server's envelopes. A newer server may add anything and an older one
/// may lack fields; one unusable row never costs the others.
public enum Decoding {
    private struct Envelope<Payload: Decodable>: Decodable {
        var ok: Bool
        var data: Payload?
    }

    private struct Refusal: Decodable {
        struct Detail: Decodable { var message: String? }
        var ok: Bool
        var error: Detail?
    }

    private struct Health: Decodable {
        struct Versions: Decodable {
            var app: String
            var md_fmt: Int
        }
        var versions: Versions
    }

    /// An array element that may not decode.
    private struct Lossy<Value: Decodable>: Decodable {
        var value: Value?
        init(from decoder: Decoder) throws { value = try? Value(from: decoder) }
    }

    private struct Payload: Decodable {
        var projects: [Lossy<ProjectRow>]
        var rows: [Lossy<QuestionRow>]
    }

    private struct ProjectRow: Decodable {
        var shortcode: String
        var open: Lossy<Int>?
        var doing: Lossy<Int>?
        var to_decide: Lossy<Int>?
        var error: Lossy<Message>?
    }

    private struct Message: Decodable { var message: String? }

    private struct QuestionRow: Decodable {
        var id: String
        var project: String
        var question: String
        var status: String
        var clarify: Lossy<Clarify>?
    }

    private struct Clarify: Decodable {}

    /// Whether this is `GET /api/health` of a `ticket serve`.
    public static func isTicketHealth(_ data: Data) -> Bool {
        guard let envelope = try? JSONDecoder().decode(Envelope<Health>.self, from: data) else {
            return false
        }
        return envelope.ok && envelope.data != nil
    }

    /// `nil`: not an inbox.
    public static func inbox(_ data: Data) -> Inbox? {
        guard let envelope = try? JSONDecoder().decode(Envelope<Payload>.self, from: data),
            envelope.ok, let payload = envelope.data
        else { return nil }
        let projects = payload.projects.compactMap(\.value).filter { isPlain($0.shortcode) }.map { row in
            Inbox.Project(
                code: row.shortcode, open: row.open?.value, doing: row.doing?.value,
                toDecide: row.to_decide?.value,
                error: row.error.map { $0.value?.message ?? "could not be read" })
        }
        let questions = payload.rows.compactMap(\.value)
            .filter { $0.status == "open" && $0.clarify == nil && isPlain($0.project) && isPlain($0.id) }
            .map { Inbox.Question(project: $0.project, id: $0.id, text: $0.question) }
        return Inbox(projects: projects, questions: questions)
    }

    /// A code or id: it becomes a path segment of a link.
    private static func isPlain(_ name: String) -> Bool {
        !name.isEmpty && name.utf8.allSatisfy { byte in
            byte < 0x80 && (Character(UnicodeScalar(byte)).isLetter
                || Character(UnicodeScalar(byte)).isNumber || byte == UInt8(ascii: "-")
                || byte == UInt8(ascii: "_"))
        }
    }

    /// The message of an error envelope.
    public static func errorMessage(_ data: Data) -> String? {
        guard let refusal = try? JSONDecoder().decode(Refusal.self, from: data), !refusal.ok else {
            return nil
        }
        return refusal.error?.message
    }
}
