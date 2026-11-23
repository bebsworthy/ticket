import Foundation

/// A minimal runner: XCTest and Swift Testing need Xcode, this does not.
final class Harness: @unchecked Sendable {
    static let shared = Harness()
    private let lock = NSLock()
    private var current = ""
    private(set) var checks = 0
    private(set) var failures: [String] = []

    func begin(_ name: String) { lock.withLock { current = name } }

    func check(_ ok: Bool, _ what: @autoclosure () -> String, file: StaticString, line: UInt) {
        lock.withLock {
            checks += 1
            guard !ok else { return }
            let place = "\(file)".split(separator: "/").last ?? ""
            let failure = "FAIL \(current): \(what()) (\(place):\(line))"
            failures.append(failure)
            print(failure)
        }
    }
}

func expect(
    _ ok: Bool, _ what: @autoclosure () -> String = "expectation", file: StaticString = #filePath,
    line: UInt = #line
) {
    Harness.shared.check(ok, what(), file: file, line: line)
}

func expectEqual<T: Equatable>(
    _ got: T, _ want: T, _ what: @autoclosure () -> String = "", file: StaticString = #filePath,
    line: UInt = #line
) {
    Harness.shared.check(
        got == want, "\(what()) got \(got), want \(want)", file: file, line: line)
}

struct Test: Sendable {
    let name: String
    let body: @Sendable () async throws -> Void

    init(_ name: String, _ body: @escaping @Sendable () async throws -> Void) {
        self.name = name
        self.body = body
    }
}

func run(_ tests: [Test], only filter: String?) async -> Bool {
    var count = 0
    for test in tests where filter.map({ test.name.contains($0) }) ?? true {
        count += 1
        Harness.shared.begin(test.name)
        do { try await test.body() } catch {
            expect(false, "threw \(error)")
        }
    }
    let failed = Harness.shared.failures.count
    print("\(count) tests, \(Harness.shared.checks) checks, \(failed) failed")
    return failed == 0 && count > 0
}

/// Poll until `condition` holds; `false` at the limit.
func eventually(
    _ limit: TimeInterval = 5, every: TimeInterval = 0.02, _ condition: () async -> Bool
) async -> Bool {
    let deadline = Date().addingTimeInterval(limit)
    while true {
        if await condition() { return true }
        if Date() > deadline { return false }
        try? await Task.sleep(nanoseconds: UInt64(every * 1_000_000_000))
    }
}

/// A throwaway directory, removed when the body ends.
func withTemporaryDirectory<T>(_ body: (URL) async throws -> T) async throws -> T {
    let base = URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath()
    let directory = base.appendingPathComponent("ticket-menubar-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    return try await body(directory)
}

/// A child process. Not `waitUntilExit`: off the main thread it can miss the
/// exit and wait for ever.
final class Child: @unchecked Sendable {
    let process = Process()
    private let exited = DispatchSemaphore(value: 0)

    init(_ executable: String, _ arguments: [String]) {
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = arguments
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        process.terminationHandler = { [exited] _ in exited.signal() }
    }

    var pid: Int32 { process.processIdentifier }
    var isRunning: Bool { process.isRunning }

    /// Whether it ended within `limit` seconds, by itself.
    func wait(_ limit: TimeInterval) -> Bool {
        guard exited.wait(timeout: .now() + limit) == .success else { return false }
        exited.signal()
        return true
    }

    /// End it and wait until it is gone.
    func end() {
        guard process.isRunning else { return }
        process.terminate()
        if !wait(10) {
            kill(pid, SIGKILL)
            _ = wait(5)
        }
    }
}

/// A deterministic random source, so a failing walk can be repeated.
struct Seeded: RandomNumberGenerator {
    var state: UInt64
    mutating func next() -> UInt64 {
        state = state &+ 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}
