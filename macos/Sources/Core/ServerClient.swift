import Foundation

public enum InboxAnswer: Sendable, Equatable {
    case inbox(Inbox)
    /// The server is too old to have the route.
    case unsupported
    /// Anything else; what is known stays.
    case failed(String)
}

/// What the app asks a server. Only reads, only on loopback.
public protocol ServerAsking: Sendable {
    func probe(port: Int) async -> Probe
    func inbox(port: Int) async -> InboxAnswer
    /// The change feed; ends (or throws) when it is gone.
    func events(port: Int) -> AsyncThrowingStream<ServerSentEvent, Error>
}

/// `URLSession` without cookies, cache, credentials, proxy or redirects: the
/// port may belong to anything. `Host` is URLSession's own
/// (`127.0.0.1:<port>`) and there is no `Origin` (SPEC §7, TCK-s46e).
public final class ServerClient: ServerAsking {
    enum ClientError: Error, Equatable {
        case tooLarge
        case notAFeed(Int)
        case timedOut
    }

    /// Health is under 100 bytes; what is far longer is something else.
    static let healthLimit = 64 << 10
    static let inboxLimit = 32 << 20
    static let probeTimeout: TimeInterval = 3
    /// The server itself answers within 2 s.
    static let inboxTimeout: TimeInterval = 10
    /// The server's heartbeat is 15 s.
    static let feedTimeout: TimeInterval = 45

    private let session: URLSession

    public init() {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.httpCookieAcceptPolicy = .never
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.urlCredentialStorage = nil
        configuration.connectionProxyDictionary = [:]
        configuration.waitsForConnectivity = false
        session = URLSession(configuration: configuration)
    }

    deinit { session.invalidateAndCancel() }

    public func probe(port: Int) async -> Probe {
        do {
            let (status, body) = try await fetch(
                port, "/api/health", timeout: Self.probeTimeout, limit: Self.healthLimit)
            if status == 200, Decoding.isTicketHealth(body) { return .ticket }
            return .other("HTTP \(status)")
        } catch { return Self.probe(for: error) }
    }

    static func probe(for error: Error) -> Probe {
        if error is CancellationError { return .silent }
        if let error = error as? ClientError { return error == .timedOut ? .silent : .other("\(error)") }
        switch (error as? URLError)?.code {
        case .cannotConnectToHost: return .refused
        // Something answered, and not in HTTP.
        case .networkConnectionLost, .badServerResponse, .cannotParseResponse, .cannotDecodeRawData,
            .cannotDecodeContentData, .zeroByteResource, .dataLengthExceedsMaximum, .httpTooManyRedirects,
            .secureConnectionFailed:
            return .other((error as NSError).localizedDescription)
        // Nobody's answer: not a reason to call the port taken at once.
        default: return .silent
        }
    }

    public func inbox(port: Int) async -> InboxAnswer {
        do {
            let (status, body) = try await fetch(
                port, "/api/questions", timeout: Self.inboxTimeout, limit: Self.inboxLimit)
            if status == 404 { return .unsupported }
            if status == 200, let inbox = Decoding.inbox(body) { return .inbox(inbox) }
            return .failed(Decoding.errorMessage(body) ?? "the server's answer could not be read")
        } catch {
            return .failed((error as NSError).localizedDescription)
        }
    }

    public func events(port: Int) -> AsyncThrowingStream<ServerSentEvent, Error> {
        let chunks = stream(port, "/api/events", accept: "text/event-stream", timeout: Self.feedTimeout)
        return AsyncThrowingStream { continuation in
            let task = Task {
                var parser = ServerSentEventParser()
                do {
                    for try await chunk in chunks {
                        switch chunk {
                        case .head(let status, let type):
                            guard status == 200, type == "text/event-stream" else {
                                throw ClientError.notAFeed(status)
                            }
                        case .body(let data):
                            for event in try parser.feed(data) { continuation.yield(event) }
                        }
                    }
                    continuation.finish()
                } catch { continuation.finish(throwing: error) }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    /// A whole body, bounded in size and in total time (URLSession's own
    /// timeout only bounds silence).
    private func fetch(
        _ port: Int, _ path: String, timeout: TimeInterval, limit: Int
    ) async throws -> (Int, Data) {
        try await withThrowingTaskGroup(of: (Int, Data).self) { group in
            let chunks = stream(port, path, accept: "application/json", timeout: timeout)
            group.addTask {
                var status = 0
                var body = Data()
                for try await chunk in chunks {
                    switch chunk {
                    case .head(let code, _): status = code
                    case .body(let data):
                        guard body.count + data.count <= limit else { throw ClientError.tooLarge }
                        body.append(data)
                    }
                }
                try Task.checkCancellation()
                return (status, body)
            }
            group.addTask {
                try await Task.sleep(nanoseconds: UInt64(timeout * 1_000_000_000))
                throw ClientError.timedOut
            }
            defer { group.cancelAll() }
            guard let result = try await group.next() else { throw CancellationError() }
            return result
        }
    }

    private enum Chunk: Sendable {
        case head(status: Int, type: String?)
        case body(Data)
    }

    private func stream(
        _ port: Int, _ path: String, accept: String, timeout: TimeInterval
    ) -> AsyncThrowingStream<Chunk, Error> {
        var request = URLRequest(url: ServerURL.api(port: port, path: path))
        request.timeoutInterval = timeout
        request.setValue(accept, forHTTPHeaderField: "Accept")
        request.httpShouldHandleCookies = false
        let task = session.dataTask(with: request)
        return AsyncThrowingStream { continuation in
            task.delegate = Receiver(continuation)
            continuation.onTermination = { _ in task.cancel() }
            task.resume()
        }
    }

    private final class Receiver: NSObject, URLSessionDataDelegate, Sendable {
        private let continuation: AsyncThrowingStream<Chunk, Error>.Continuation

        init(_ continuation: AsyncThrowingStream<Chunk, Error>.Continuation) {
            self.continuation = continuation
        }

        func urlSession(
            _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
            completionHandler: @escaping @Sendable (URLSession.ResponseDisposition) -> Void
        ) {
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            continuation.yield(.head(status: status, type: response.mimeType))
            completionHandler(.allow)
        }

        func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
            continuation.yield(.body(data))
        }

        func urlSession(
            _ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?
        ) {
            continuation.finish(throwing: error)
        }

        func urlSession(
            _ session: URLSession, task: URLSessionTask,
            willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
            completionHandler: @escaping @Sendable (URLRequest?) -> Void
        ) {
            completionHandler(nil)
        }
    }
}

/// The addresses of a server's pages. Always loopback by address, the name
/// its request boundary accepts everywhere.
public enum ServerURL {
    static func api(port: Int, path: String) -> URL { page(port: port, segments: [], suffix: path) }

    public static func picker(port: Int) -> URL { page(port: port, segments: [], suffix: "/") }
    public static func inbox(port: Int) -> URL { page(port: port, segments: ["q"]) }
    public static func board(port: Int, project: String) -> URL {
        page(port: port, segments: [project])
    }
    public static func question(port: Int, project: String, id: String) -> URL {
        page(port: port, segments: [project, "q", id])
    }

    /// Every segment is percent-encoded, so a code can never leave its place.
    private static func page(port: Int, segments: [String], suffix: String = "") -> URL {
        var components = URLComponents()
        components.scheme = "http"
        components.host = "127.0.0.1"
        components.port = port
        let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_~")
        components.percentEncodedPath =
            segments.map { "/" + ($0.addingPercentEncoding(withAllowedCharacters: allowed) ?? "") }
            .joined() + suffix
        // Scheme, host and an encoded path always make a URL.
        return components.url ?? URL(fileURLWithPath: "/")
    }
}
