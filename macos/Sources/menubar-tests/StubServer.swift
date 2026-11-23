import Darwin
import Foundation

/// A loopback HTTP server with canned answers, one thread per connection.
final class StubServer: @unchecked Sendable {
    struct Reply {
        var status = 200
        var type = "application/json"
        var headers: [String] = []
        var body = ""
        /// Sent after the body, piece by piece, then the connection closes
        /// unless `hold`.
        var stream: [String] = []
        var hold = false
        /// Replaces the whole answer.
        var raw: [UInt8]?
        var delay: TimeInterval = 0

        static func json(_ body: String, status: Int = 200) -> Reply { Reply(status: status, body: body) }
        static func feed(_ frames: [String], hold: Bool = true) -> Reply {
            Reply(type: "text/event-stream", stream: frames, hold: hold)
        }
    }

    private let lock = NSLock()
    private var stopped = false
    private let closed = DispatchSemaphore(value: 0)
    private var routes: [String: Reply] = [:]
    private var open: Set<Int32> = []
    private var held: Set<Int32> = []
    private var log: [(path: String, headers: [String])] = []
    let port: Int

    init(port: Int = 0, routes: [String: Reply] = [:]) throws {
        signal(SIGPIPE, SIG_IGN)
        self.routes = routes
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = UInt16(port).bigEndian
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        let size = socklen_t(MemoryLayout<sockaddr_in>.size)
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, size) }
        }
        guard bound == 0, listen(fd, 32) == 0 else {
            close(fd)
            throw POSIXError(.EADDRINUSE)
        }
        var got = sockaddr_in()
        var length = size
        _ = withUnsafeMutablePointer(to: &got) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &length) }
        }
        self.port = Int(UInt16(bigEndian: got.sin_port))
        Thread.detachNewThread { [self] in accepting(fd) }
    }

    /// The port is free when it returns. Only the accepting thread closes
    /// the listener: its number could be another socket's a moment later.
    func stop() {
        let first = lock.withLock {
            defer { stopped = true }
            return !stopped
        }
        guard first else { return }
        closed.wait()
        lock.withLock { for fd in open { shutdown(fd, SHUT_RDWR) } }
    }

    func set(_ path: String, _ reply: Reply) { lock.withLock { routes[path] = reply } }
    func requests(_ path: String) -> Int { lock.withLock { log.filter { $0.path == path }.count } }
    func headers(_ path: String) -> [String] {
        lock.withLock { log.last { $0.path == path }?.headers ?? [] }
    }
    /// Connections being held open on a feed.
    var feeds: Int { lock.withLock { held.count } }

    /// Send a frame on every held feed.
    func push(_ text: String) {
        lock.withLock { for fd in held { Self.send(fd, Array(text.utf8)) } }
    }
    func dropFeeds() { lock.withLock { for fd in held { shutdown(fd, SHUT_RDWR) } } }

    private func accepting(_ fd: Int32) {
        defer {
            close(fd)
            closed.signal()
        }
        var watch = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
        while true {
            let ready = poll(&watch, 1, 10)
            if lock.withLock({ stopped }) { return }
            guard ready > 0 else { continue }
            let client = accept(fd, nil, nil)
            guard client >= 0 else { continue }
            lock.withLock { _ = open.insert(client) }
            Thread.detachNewThread { [self] in
                serve(client)
                lock.withLock {
                    open.remove(client)
                    held.remove(client)
                }
                close(client)
            }
        }
    }

    private func serve(_ fd: Int32) {
        var request: [UInt8] = []
        var chunk = [UInt8](repeating: 0, count: 4096)
        while request.suffix(4) != Array("\r\n\r\n".utf8)[...] {
            let count = read(fd, &chunk, chunk.count)
            guard count > 0 else { return }
            request += chunk.prefix(count)
        }
        let lines = String(decoding: request, as: UTF8.self).components(separatedBy: "\r\n")
        let path = lines[0].split(separator: " ").dropFirst().first.map(String.init) ?? ""
        let reply: Reply = lock.withLock {
            log.append((path, Array(lines.dropFirst())))
            return routes[path] ?? Reply(status: 404, body: #"{"ok":false,"error":{"code":"not-found","message":"no"}}"#)
        }
        if reply.delay > 0 { Thread.sleep(forTimeInterval: reply.delay) }
        if let raw = reply.raw {
            Self.send(fd, raw)
            return
        }
        var head = "HTTP/1.1 \(reply.status) X\r\nContent-Type: \(reply.type)\r\nConnection: close\r\n"
        for header in reply.headers { head += header + "\r\n" }
        if reply.stream.isEmpty, !reply.hold { head += "Content-Length: \(reply.body.utf8.count)\r\n" }
        Self.send(fd, Array((head + "\r\n" + reply.body).utf8))
        for piece in reply.stream { Self.send(fd, Array(piece.utf8)) }
        guard reply.hold else { return }
        lock.withLock { _ = held.insert(fd) }
        while read(fd, &chunk, chunk.count) > 0 {}
    }

    private static func send(_ fd: Int32, _ bytes: [UInt8]) {
        var sent = 0
        while sent < bytes.count {
            let count = bytes[sent...].withUnsafeBytes { write(fd, $0.baseAddress, $0.count) }
            guard count > 0 else { return }
            sent += count
        }
    }
}

let hello = "event: hello\ndata: {\"type\":\"hello\"}\n\n"
let frame = "event: project\ndata: {\"type\":\"project\",\"project\":\"AAA\",\"kind\":\"changed\"}\n\n"

/// A stub that answers like a ticket server.
func ticketStub(port: Int = 0) throws -> StubServer {
    try StubServer(
        port: port,
        routes: [
            "/api/health": .json(Fixture.health), "/api/questions": .json(Fixture.questions),
            "/api/events": .feed([hello]),
        ])
}

/// A port nothing listens on.
func freePort() throws -> Int {
    let stub = try StubServer()
    stub.stop()
    return stub.port
}
