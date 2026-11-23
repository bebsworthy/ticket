import Foundation

/// The `launchctl` calls the app makes, all on its own label.
public protocol LaunchctlDriving: Sendable {
    func job() async -> JobObservation
    /// `nil`, or launchctl's message. Already loaded is not an error.
    func bootstrap(_ plist: URL) async -> String?
    /// `nil`, or launchctl's message. Not loaded is not an error. Returns
    /// before the process is gone.
    func bootout() async -> String?
    /// The value launchd passes to new processes, if any.
    func sessionVariable(_ name: String) async -> String?
}

public struct Launchctl: LaunchctlDriving {
    private static let path = "/bin/launchctl"
    private let label: String
    private let domain = "gui/\(getuid())"
    private var target: String { "\(domain)/\(label)" }

    public init(label: String) { self.label = label }

    private func launchctl(_ arguments: String...) async -> ProcessResult {
        await ProcessRunner.run(Self.path, arguments, timeout: 10)
    }

    public func job() async -> JobObservation {
        LaunchctlOutput.job(await launchctl("print", target))
    }

    public func bootstrap(_ plist: URL) async -> String? {
        let result = await launchctl("bootstrap", domain, plist.path)
        if result.status == 0, !result.timedOut { return nil }
        // Every failure is "5: Input/output error", "already loaded" too.
        if case .loaded = await job() { return nil }
        return result.message
    }

    public func bootout() async -> String? {
        LaunchctlOutput.bootoutError(await launchctl("bootout", target))
    }

    public func sessionVariable(_ name: String) async -> String? {
        let result = await launchctl("getenv", name)
        guard result.status == 0 else { return nil }
        let value = result.output.trimmingCharacters(in: .newlines)
        return value.isEmpty ? nil : value
    }
}

/// Reading `launchctl`'s answers. `print` is made for people, so only what is
/// needed is read and anything unexpected is `.unknown`, never a guess.
public enum LaunchctlOutput {
    /// "Could not find service".
    static let notFound: Int32 = 113
    /// `bootout`: no such process, not found, still on its way out.
    static let alreadyOut: Set<Int32> = [0, 3, notFound, 36]

    public static func job(_ result: ProcessResult) -> JobObservation {
        if result.timedOut { return .unknown("launchctl did not answer") }
        if result.status == notFound { return .notLoaded }
        guard result.status == 0 else { return .unknown("launchctl: \(result.message)") }
        guard let info = jobInfo(result.output) else {
            return .unknown("launchctl gave an answer this app cannot read")
        }
        return .loaded(info)
    }

    public static func bootoutError(_ result: ProcessResult) -> String? {
        if result.timedOut { return "launchctl did not answer" }
        return alreadyOut.contains(result.status) ? nil : result.message
    }

    /// The service's own lines are indented by one tab; nested blocks (spawn
    /// coalitions, environment) by more and are skipped, `arguments` aside.
    static func jobInfo(_ text: String) -> JobInfo? {
        var values: [String: String] = [:]
        var arguments: [String] = []
        var block: String?
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let depth = line.prefix { $0 == "\t" }.count
            let content = line.dropFirst(depth)
            if depth == 1 {
                if content == "}" {
                    block = nil
                } else if content.hasSuffix(" = {") {
                    block = String(content.dropLast(4))
                } else if block == nil, let sign = content.range(of: " = ") {
                    values[String(content[..<sign.lowerBound])] = String(content[sign.upperBound...])
                }
            } else if block == "arguments", depth == 2 {
                arguments.append(String(content))
            }
        }
        guard values["state"] != nil else { return nil }
        var info = JobInfo(
            runs: values["runs"].flatMap { Int($0) } ?? 0, lastExit: .neverExited,
            arguments: arguments)
        if let pid = values["pid"].flatMap({ Int32($0) }), pid > 0 { info.pid = pid }
        if let signal = values["last terminating signal"] {
            info.lastExit = .signal(signal)
        } else if let exit = values["last exit code"] {
            // "0", "1", "78: EX_CONFIG", "(never exited)"
            if let code = Int(exit.prefix { $0 != ":" }) { info.lastExit = .code(code) }
        }
        return info
    }
}
