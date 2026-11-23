import Foundation

public struct ProcessResult: Sendable, Equatable {
    public var status: Int32
    public var output: String
    public var errors: String
    public var timedOut: Bool

    public init(status: Int32, output: String = "", errors: String = "", timedOut: Bool = false) {
        self.status = status
        self.output = output
        self.errors = errors
        self.timedOut = timedOut
    }

    /// One line that says what went wrong.
    public var message: String {
        if timedOut { return "no answer in time" }
        let lines = (errors + "\n" + output).split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && !$0.hasPrefix("Try re-running the command as root") }
        return lines.first ?? "exit code \(status)"
    }
}

/// Runs a program off the main thread: an absolute path and an argument
/// array, never a shell. Output is capped and the run is bounded.
public enum ProcessRunner {
    static let outputLimit = 1 << 20

    public static func run(
        _ executable: String, _ arguments: [String], environment: [String: String]? = nil,
        timeout: TimeInterval
    ) async -> ProcessResult {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .utility).async {
                continuation.resume(
                    returning: runBlocking(
                        executable, arguments, environment: environment, timeout: timeout))
            }
        }
    }

    private static func runBlocking(
        _ executable: String, _ arguments: [String], environment: [String: String]?,
        timeout: TimeInterval
    ) -> ProcessResult {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = arguments
        process.currentDirectoryURL = URL(fileURLWithPath: "/")
        if let environment { process.environment = environment }
        process.standardInput = FileHandle.nullDevice

        let output = Collector()
        let errors = Collector()
        process.standardOutput = output.pipe
        process.standardError = errors.pipe
        let exited = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in exited.signal() }
        do { try process.run() } catch {
            output.close()
            errors.close()
            return ProcessResult(status: -1, errors: error.localizedDescription)
        }
        output.start()
        errors.start()

        var timedOut = false
        if exited.wait(timeout: .now() + timeout) == .timedOut {
            timedOut = true
            process.terminate()
            if exited.wait(timeout: .now() + 1) == .timedOut {
                kill(process.processIdentifier, SIGKILL)
                _ = exited.wait(timeout: .now() + 1)
            }
        }
        // A grandchild can hold the pipes open; do not wait for it.
        let deadline = DispatchTime.now() + 1
        let result = ProcessResult(
            status: process.isRunning ? -1 : process.terminationStatus,
            output: output.text(by: deadline), errors: errors.text(by: deadline),
            timedOut: timedOut)
        return result
    }

    /// Drains one pipe on its own queue.
    private final class Collector: @unchecked Sendable {
        let pipe = Pipe()
        private let lock = NSLock()
        private var data = Data()
        private let ended = DispatchSemaphore(value: 0)

        func start() {
            pipe.fileHandleForReading.readabilityHandler = { [self] handle in
                let chunk = handle.availableData
                guard !chunk.isEmpty else {
                    handle.readabilityHandler = nil
                    ended.signal()
                    return
                }
                lock.withLock {
                    let room = ProcessRunner.outputLimit - data.count
                    if room > 0 { data.append(chunk.prefix(room)) }
                }
            }
        }

        func close() { pipe.fileHandleForReading.readabilityHandler = nil }

        func text(by deadline: DispatchTime) -> String {
            _ = ended.wait(timeout: deadline)
            close()
            return lock.withLock { String(decoding: data, as: UTF8.self) }
        }
    }
}
