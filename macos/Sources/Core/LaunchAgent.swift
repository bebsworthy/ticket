import Foundation

/// The launchd agent's property list.
public struct LaunchAgent: Sendable, Equatable {
    static let envPath = "/usr/bin/env"

    public var label: String
    public var binaryPath: String
    public var port: Int
    public var logFile: URL
    /// Set for the server on top of launchd's own environment.
    public var environment: [String: String]
    /// Variables launchd would pass on (`launchctl setenv`) that would put
    /// the server inside a project. A property list cannot unset a variable,
    /// and an empty `TICKET_PROJECT` is an error, so they go through `env -u`.
    public var removedVariables: [String]

    /// Never inherited by the server: either would pick a boot project.
    public static let scopedVariables = ["TICKET_PROJECT", "TICKET_WORKTREE"]

    /// launchd's PATH is `/usr/bin:/bin:/usr/sbin:/sbin`. The server only
    /// spawns git, for the actor (`git config user.name`); Homebrew's git
    /// reads another system config than Apple's, so it is found first here
    /// as it is in a terminal.
    static let path = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"

    public init(
        label: String, binaryPath: String, port: Int, logFile: URL,
        environment: [String: String] = [:], removedVariables: [String] = []
    ) {
        self.label = label
        self.binaryPath = binaryPath
        self.port = port
        self.logFile = logFile
        self.environment = environment
        self.removedVariables = removedVariables
    }

    public var arguments: [String] {
        let serve = [binaryPath, "serve", "--no-open", "--port", String(port)]
        guard !removedVariables.isEmpty else { return serve }
        return [Self.envPath] + removedVariables.flatMap { ["-u", $0] } + serve
    }

    public func propertyList() throws -> Data {
        var variables = ["PATH": Self.path]
        variables.merge(environment) { _, given in given }
        for name in Self.scopedVariables { variables[name] = nil }
        let values: [String: Any] = [
            "Label": label,
            "ProgramArguments": arguments,
            // In no project, so `/` is the picker.
            "WorkingDirectory": "/",
            "EnvironmentVariables": variables,
            // Restart after a crash only. This implies RunAtLoad, so the
            // file's location is what decides about login.
            "KeepAlive": ["SuccessfulExit": false],
            "StandardOutPath": logFile.path,
            "StandardErrorPath": logFile.path,
            // The server drains for at most 2 s.
            "ExitTimeOut": 5,
            // It answers a person, so no background throttling.
            "ProcessType": "Interactive",
            // launchd's default is 256 open files for every project, feed
            // and browser tab together.
            "SoftResourceLimits": ["NumberOfFiles": 8192],
            "AssociatedBundleIdentifiers": [AppConfig.bundleIdentifier],
        ]
        return try PropertyListSerialization.data(fromPropertyList: values, format: .xml, options: 0)
    }
}

/// Where the agent's property list is, and moving it. The location is the
/// "start at login" setting: launchd loads `~/Library/LaunchAgents` at login
/// and nothing else. Moving the file never touches a running server.
public struct AgentFiles: Sendable {
    private let config: AppConfig

    public init(_ config: AppConfig) { self.config = config }

    /// The setting as it is on disk, not as it was asked for.
    public var startsAtLogin: Bool { exists(config.loginPlist) }

    /// The file to bootstrap, if one was written.
    public var current: URL? {
        if startsAtLogin { return config.loginPlist }
        return exists(config.supportPlist) ? config.supportPlist : nil
    }

    /// Write `agent` where the login setting says, and return the file.
    @discardableResult
    public func write(_ agent: LaunchAgent) throws -> URL {
        try put(agent, startsAtLogin ? config.loginPlist : config.supportPlist)
    }

    /// Rewrite an existing file; `false` when there is none or it is current.
    @discardableResult
    public func refresh(_ agent: LaunchAgent) throws -> Bool {
        guard let current else { return false }
        let data = try agent.propertyList()
        if (try? Data(contentsOf: current)) == data { return false }
        try put(agent, current)
        return true
    }

    /// Turn the login setting on (needs `agent`) or off.
    public func setStartsAtLogin(_ on: Bool, agent: LaunchAgent?) throws {
        if on {
            guard let agent else { throw AgentFileError.noBinary }
            try put(agent, config.loginPlist)
            try removeIfPresent(config.supportPlist)
        } else {
            if let agent { try put(agent, config.supportPlist) }
            try removeIfPresent(config.loginPlist)
        }
    }

    @discardableResult
    private func put(_ agent: LaunchAgent, _ file: URL) throws -> URL {
        let manager = FileManager.default
        try manager.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try agent.propertyList().write(to: file, options: .atomic)
        // launchd refuses a file others can write.
        try manager.setAttributes([.posixPermissions: 0o644], ofItemAtPath: file.path)
        return file
    }

    private func removeIfPresent(_ file: URL) throws {
        guard exists(file) else { return }
        try FileManager.default.removeItem(at: file)
    }

    private func exists(_ file: URL) -> Bool { FileManager.default.fileExists(atPath: file.path) }
}

public enum AgentFileError: Error, LocalizedError, Equatable {
    case noBinary

    public var errorDescription: String? {
        "ticket was not found: choose it first"
    }
}
