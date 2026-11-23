import Foundation

/// Finding and checking the `ticket` program. Login items and launchd have no
/// shell PATH, so it is found once and kept as an absolute path.
public enum Binary {
    /// Where `cargo install`, people and Homebrew put it, in that order. The
    /// app's own PATH is not searched: it depends on how the app was opened.
    public static func candidates(home: URL) -> [String] {
        ["\(home.path)/.cargo/bin", "\(home.path)/.local/bin", "/opt/homebrew/bin", "/usr/local/bin"]
            .map { "\($0)/ticket" }
    }

    public static func observe(path: String?, system: SystemProbing) -> BinaryObservation {
        guard let path, system.isExecutableFile(path) else { return .missing(path) }
        return .found(path)
    }

    /// `nil` when `path` is ticket, else what is wrong with it.
    public static func problem(at path: String, system: SystemProbing = SystemProbe()) async -> String? {
        guard path.hasPrefix("/") else { return "Not an absolute path" }
        guard system.file(path) != nil else { return "There is no file at \(path)" }
        guard system.isExecutableFile(path) else { return "\(path) is not a program" }
        let result = await ProcessRunner.run(path, ["version"], environment: checkEnvironment, timeout: 10)
        return problem(path: path, result: result)
    }

    /// Nothing of the app's environment reaches the program being checked.
    static let checkEnvironment = ["PATH": "/usr/bin:/bin", "LC_ALL": "C"]

    static func problem(path: String, result: ProcessResult) -> String? {
        if result.timedOut { return "\(path) did not answer `version`" }
        guard result.status == 0 else { return "\(path) could not run: \(result.message)" }
        let first = result.output.split(whereSeparator: \.isNewline).first ?? ""
        let words = first.split(separator: " ")
        guard words.count == 2, words[0] == "ticket", words[1].first?.isNumber == true else {
            return "\(path) is another program"
        }
        return nil
    }
}
