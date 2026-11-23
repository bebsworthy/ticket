import Foundation

@testable import Core

func data(_ text: String) -> Data { Data(text.utf8) }

func inboxJSON(projects: String = "[]", rows: String = "[]") -> Data {
    data(#"{"ok":true,"data":{"projects":\#(projects),"rows":\#(rows),"total":0,"shown":0}}"#)
}

let decodingTests: [Test] = [
    Test("health is told by its shape") {
        expect(Decoding.isTicketHealth(data(Fixture.health)))
        expect(Decoding.isTicketHealth(data(#"{"ok":true,"data":{"versions":{"app":"9","md_fmt":99,"x":1},"new":[]}}"#)))
        for other in [
            "", "ok", "{}", "[]", "null", #"{"ok":true}"#, #"{"ok":true,"data":{}}"#,
            #"{"ok":false,"data":{"versions":{"app":"0.1.0","md_fmt":18}}}"#,
            #"{"ok":true,"data":{"versions":{"app":1,"md_fmt":18}}}"#,
            #"{"status":"UP"}"#, "<html></html>", "\u{0}\u{1}",
        ] {
            expect(!Decoding.isTicketHealth(data(other)), other)
        }
    },
    Test("a real inbox") {
        guard let inbox = Decoding.inbox(data(Fixture.questions)) else { return expect(false, "nil") }
        expectEqual(inbox.projects.map(\.code), ["AAA", "BBB", "CCC"])
        expectEqual(inbox.projects[0], Inbox.Project(code: "AAA", open: 1, doing: 1, toDecide: 1))
        expect(inbox.projects[2].error?.contains("is missing") == true)
        expectEqual(inbox.projects[2].open, nil)
        expectEqual(inbox.toDecide, 1)
        // The one flagged for clarification is not the human's to decide.
        expectEqual(
            inbox.questions,
            [Inbox.Question(project: "AAA", id: "q-vhwwrps", text: "Which cache should we use?")])
    },
    Test("garbage is not an inbox") {
        for other in [
            "", "{", "null", "[]", #"{"ok":true}"#, #"{"ok":true,"data":null}"#,
            #"{"ok":true,"data":{"projects":{},"rows":[]}}"#, #"{"ok":true,"data":{"projects":[]}}"#,
            #"{"ok":false,"data":{"projects":[],"rows":[]}}"#,
            String(Fixture.questions.prefix(Fixture.questions.count / 2)), "\u{FF}\u{FE}",
        ] {
            expectEqual(Decoding.inbox(data(other)), nil, other)
        }
    },
    Test("one unusable row costs no other") {
        let inbox = Decoding.inbox(
            inboxJSON(
                projects: #"[1, null, {"open":3}, {"shortcode":"AAA","open":"many","doing":2,"to_decide":4,"error":null}, {"shortcode":"../x"}, {"shortcode":"BBB","error":7}, {"shortcode":"CCC","to_decide":-5}]"#,
                rows: #"[{}, 3, {"id":"q-1","project":"AAA","question":"Q","status":"open","clarify":null}, {"id":"q-2","project":"AAA","question":"Q","status":"open","clarify":{"by":null}}, {"id":"q-3","project":"AAA","question":"Q","status":"answered"}, {"id":"../..","project":"AAA","question":"Q","status":"open"}, {"id":"q-4","project":"AAA","question":"Q","status":"open"}]"#
            ))
        expectEqual(inbox?.projects.map(\.code), ["AAA", "BBB", "CCC"])
        expectEqual(inbox?.projects[0].open, nil)
        expectEqual(inbox?.projects[0].doing, 2)
        expectEqual(inbox?.projects[1].error, "could not be read")
        expectEqual(inbox?.toDecide, 4)
        expectEqual(inbox?.questions.map(\.id), ["q-1", "q-4"])
    },
    Test("error envelopes") {
        expect(Decoding.errorMessage(data(Fixture.notFound))?.hasPrefix("no such API route") == true)
        expectEqual(Decoding.errorMessage(data(Fixture.health)), nil)
        expectEqual(Decoding.errorMessage(data("x")), nil)
    },
    Test("good data survives a bad answer") {
        let inbox = Inbox(projects: [.init(code: "AAA", toDecide: 2)])
        var state = InboxState.unknown.receiving(.failed("x"))
        expectEqual(state, .unavailable("x"))
        state = state.receiving(.inbox(inbox))
        expectEqual(state, .known(inbox, problem: nil))
        state = state.receiving(.failed("HTTP 500"))
        expectEqual(state, .known(inbox, problem: "HTTP 500"))
        state = state.receiving(.failed("again"))
        expectEqual(state.value, inbox)
        expectEqual(state.receiving(.unsupported), .unsupported)
        expectEqual(state.receiving(.inbox(Inbox())), .known(Inbox(), problem: nil))
    },
    Test("the feed as sent") {
        var parser = ServerSentEventParser()
        let events = try parser.feed(Array(Fixture.events.utf8))
        expectEqual(events, [ServerSentEvent(name: "hello", data: #"{"fallback":{"poll_ms":10000},"type":"hello"}"#)])
    },
    Test("the feed in any chunks and line endings") {
        let text = "\u{FEFF}: hi\n\nevent: a\ndata: ünï ☃ 😀\ndata: two\n\nid: 1\nretry: 5\n\ndata\n\ndata:x\n\nevent:lost\n\n"
        let want = [
            ServerSentEvent(name: "a", data: "ünï ☃ 😀\ntwo"), ServerSentEvent(name: "message", data: ""),
            ServerSentEvent(name: "message", data: "x"),
        ]
        for ending in ["\n", "\r\n", "\r"] {
            let bytes = Array(text.replacingOccurrences(of: "\n", with: ending).utf8)
            for size in [1, 2, 3, 5, 7, 1000] {
                var parser = ServerSentEventParser()
                var got: [ServerSentEvent] = []
                for start in stride(from: 0, to: bytes.count, by: size) {
                    got += try parser.feed(bytes[start..<min(start + size, bytes.count)])
                }
                expectEqual(got, want, "\(ending.debugDescription) by \(size)")
            }
        }
    },
    Test("the feed has a limit") {
        var parser = ServerSentEventParser()
        do {
            for _ in 0..<40 { _ = try parser.feed([UInt8](repeating: 65, count: 64 << 10)) }
            expect(false, "an endless line")
        } catch {}
        parser = ServerSentEventParser()
        do {
            for _ in 0..<40 { _ = try parser.feed(Array("data: ".utf8) + [UInt8](repeating: 65, count: 64 << 10) + [10]) }
            expect(false, "an endless event")
        } catch {}
    },
]
