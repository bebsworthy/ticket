import Foundation

@testable import Core

let clientTests: [Test] = [
    Test("who has the port") {
        let client = ServerClient()
        let stub = try ticketStub()
        var probe = await client.probe(port: stub.port)
        expectEqual(probe, .ticket)
        let replies: [StubServer.Reply] = [
            .json("{}"), .json(Fixture.health, status: 500), .json("", status: 204), .json("", status: 401),
            .init(type: "text/html", body: "<html>"), .init(raw: Array("SSH-2.0-x\r\n".utf8)),
            .init(raw: [0, 1, 2, 255, 13, 10, 13, 10]), .init(raw: []),
            .init(body: String(repeating: "x", count: 100_000)),
            .init(status: 302, headers: ["Location: http://127.0.0.1:\(stub.port)/api/other"]),
        ]
        stub.set("/api/other", .json(Fixture.health))
        for reply in replies {
            stub.set("/api/health", reply)
            probe = await client.probe(port: stub.port)
            guard case .other = probe else { return expect(false, "\(reply): \(probe)") }
        }
        expectEqual(stub.requests("/api/other"), 0, "redirects are not followed")
        stub.stop()
        probe = await client.probe(port: stub.port)
        expectEqual(probe, .refused)
    },
    Test("a port that does not answer, or answers for ever, is given up") {
        let client = ServerClient()
        let stub = try ticketStub()
        stub.set("/api/health", .init(raw: [], delay: 8))
        var start = Date()
        var probe = await client.probe(port: stub.port)
        expectEqual(probe, .silent)
        expect(Date().timeIntervalSince(start) < 5)
        // Drips a byte a second: silence never lasts, the total time does.
        stub.set("/api/health", .init(stream: ["{"], hold: true))
        start = Date()
        let drip = Task {
            while !Task.isCancelled {
                stub.push(" ")
                try? await Task.sleep(nanoseconds: 500_000_000)
            }
        }
        probe = await client.probe(port: stub.port)
        drip.cancel()
        expectEqual(probe, .silent)
        expect(Date().timeIntervalSince(start) < 6)
    },
    Test("what a request carries") {
        let client = ServerClient()
        let stub = try ticketStub()
        stub.set("/api/questions", .init(headers: ["Set-Cookie: a=b; Path=/"], body: Fixture.questions))
        for _ in 0..<2 { _ = await client.inbox(port: stub.port) }
        let headers = stub.headers("/api/questions").map { $0.lowercased() }
        expect(headers.contains("host: 127.0.0.1:\(stub.port)"), "\(headers)")
        expect(!headers.contains { $0.hasPrefix("origin:") || $0.hasPrefix("cookie:") || $0.hasPrefix("referer:") })
        expectEqual(stub.requests("/api/questions"), 2, "nothing is cached")
    },
    Test("the inbox route") {
        let client = ServerClient()
        let stub = try ticketStub()
        var answer = await client.inbox(port: stub.port)
        guard case .inbox(let inbox) = answer else { return expect(false, "\(answer)") }
        expectEqual(inbox.projects.count, 3)
        stub.set("/api/questions", .json(Fixture.notFound, status: 404))
        answer = await client.inbox(port: stub.port)
        expectEqual(answer, .unsupported, "an older server")
        for reply in [
            StubServer.Reply.json(#"{"ok":false,"error":{"code":"io","message":"registry is broken"}}"#, status: 500),
            .json(#"{"ok":true,"data":{"proj"#), .json("null"), .init(raw: []),
            // Says more than it sends.
            .init(raw: Array("HTTP/1.1 200 OK\r\nContent-Length: 99999\r\n\r\n{\"ok\":true".utf8)),
        ] {
            stub.set("/api/questions", reply)
            answer = await client.inbox(port: stub.port)
            guard case .failed(let problem) = answer else { return expect(false, "\(answer)") }
            expect(!problem.isEmpty)
        }
        stub.stop()
        answer = await client.inbox(port: stub.port)
        guard case .failed = answer else { return expect(false, "\(answer)") }
    },
    Test("the feed delivers, ends, and lets go") {
        let client = ServerClient()
        let stub = try ticketStub()
        stub.set("/api/events", .feed([hello]))
        let events = client.events(port: stub.port)
        let reader = Task {
            var names: [String] = []
            do {
                for try await event in events { names.append(event.name) }
            } catch { names.append("error") }
            return names
        }
        expect(await eventually { stub.feeds == 1 })
        stub.push(frame)
        stub.push(": heartbeat\n\n")
        stub.push(frame)
        try await Task.sleep(nanoseconds: 200_000_000)
        stub.dropFeeds()
        let names = await reader.value
        expectEqual(names.prefix(3), ["hello", "project", "project"])

        let again = Task { for try await _ in client.events(port: stub.port) {} }
        expect(await eventually { stub.feeds == 1 })
        again.cancel()
        expect(await eventually { stub.feeds == 0 }, "a cancelled reader closes its connection")
    },
    Test("what is not a feed is refused") {
        let client = ServerClient()
        let stub = try ticketStub()
        for reply in [StubServer.Reply.json("{}"), .json(Fixture.notFound, status: 404), .init(raw: [])] {
            stub.set("/api/events", reply)
            do {
                for try await _ in client.events(port: stub.port) { expect(false, "an event") }
                expect(false, "ended quietly")
            } catch {}
        }
    },
]
