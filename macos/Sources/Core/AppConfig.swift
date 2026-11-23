import Foundation

/// Where the app keeps its files and which launchd label it drives.
///
/// Every value can be replaced through `TICKET_MENUBAR_*` variables, so a
/// test run never touches the user's real label, plists, logs or settings.
/// The override is all or nothing: a half-set one would mix a throwaway
/// label with real directories, so it is refused.
public struct AppConfig: Sendable, Equatable {
    public static let bundleIdentifier = "dev.ticket.menubar"
    public static let standardLabel = "dev.ticket.serve"
    public static let standardPort = 7878

    /// Where `ticket` is looked for.
    public var home: URL
    /// The launchd label of the server agent.
    public var label: String
    /// The port used until the settings say otherwise.
    public var defaultPort: Int
    /// The plist's home while "start at login" is off, and the app's lock.
    public var supportDirectory: URL
    /// The plist's home while "start at login" is on.
    public var launchAgentsDirectory: URL
    public var logDirectory: URL
    /// `nil`: the app's own user defaults. Otherwise a property list file.
    public var settingsFile: URL?
    /// Extra environment for the launched server.
    public var serverEnvironment: [String: String]
    /// Whether the values above come from the override.
    public var isHermetic: Bool

    public var logFile: URL { logDirectory.appendingPathComponent("serve.log") }
    public var lockFile: URL { supportDirectory.appendingPathComponent("menubar.lock") }
    public var loginPlist: URL { launchAgentsDirectory.appendingPathComponent("\(label).plist") }
    public var supportPlist: URL { supportDirectory.appendingPathComponent("\(label).plist") }

    public static func standard(home: URL) -> AppConfig {
        let library = home.appendingPathComponent("Library")
        return AppConfig(
            home: home,
            label: standardLabel,
            defaultPort: standardPort,
            supportDirectory: library.appendingPathComponent("Application Support/\(bundleIdentifier)"),
            launchAgentsDirectory: library.appendingPathComponent("LaunchAgents"),
            logDirectory: library.appendingPathComponent("Logs/ticket"),
            settingsFile: nil,
            serverEnvironment: [:],
            isHermetic: false)
    }

    public struct OverrideError: Error, CustomStringConvertible, Equatable {
        public let description: String
    }

    static let prefix = "TICKET_MENUBAR_"
    static let required = [
        "LABEL", "PORT", "SUPPORT_DIR", "LAUNCH_AGENTS_DIR", "LOG_DIR", "DEFAULTS", "SERVER_ENV",
    ]

    /// The configuration for this process: the standard one, or the complete
    /// override found in `environment`.
    public static func resolve(environment: [String: String], home: URL) throws -> AppConfig {
        let given = environment.filter { $0.key.hasPrefix(prefix) }
        guard !given.isEmpty else { return standard(home: home) }

        func fail(_ message: String) -> OverrideError { OverrideError(description: message) }
        func value(_ name: String) -> String? { given[prefix + name].flatMap { $0.isEmpty ? nil : $0 } }

        let known = Set(required.map { prefix + $0 })
        if let unknown = given.keys.filter({ !known.contains($0) }).sorted().first {
            throw fail("unknown variable \(unknown)")
        }
        let missing = required.filter { value($0) == nil }.map { prefix + $0 }
        guard missing.isEmpty else {
            throw fail("the override is incomplete, also set: \(missing.joined(separator: ", "))")
        }
        func directory(_ name: String) throws -> URL {
            let path = value(name) ?? ""
            guard path.hasPrefix("/") else { throw fail("\(prefix)\(name) must be an absolute path") }
            return URL(fileURLWithPath: path)
        }
        let label = value("LABEL") ?? ""
        guard isValidLabel(label), label != standardLabel else {
            throw fail("\(prefix)LABEL must be a throwaway label (letters, digits, '.', '-', '_')")
        }
        guard let port = Int(value("PORT") ?? ""), Settings.isValid(port: port) else {
            throw fail("\(prefix)PORT must be a port number")
        }
        guard let object = try? JSONDecoder().decode(
            [String: String].self, from: Data((value("SERVER_ENV") ?? "").utf8))
        else { throw fail("\(prefix)SERVER_ENV must be a JSON object of strings") }
        // Without these the server would read the real registry.
        for key in ["HOME", "TICKET_REGISTRY"] where (object[key] ?? "").isEmpty {
            throw fail("\(prefix)SERVER_ENV must set \(key)")
        }
        return AppConfig(
            home: URL(fileURLWithPath: object["HOME"] ?? "/"),
            label: label,
            defaultPort: port,
            supportDirectory: try directory("SUPPORT_DIR"),
            launchAgentsDirectory: try directory("LAUNCH_AGENTS_DIR"),
            logDirectory: try directory("LOG_DIR"),
            settingsFile: try directory("DEFAULTS"),
            serverEnvironment: object,
            isHermetic: true)
    }

    /// A label becomes a file name and a launchctl target.
    static func isValidLabel(_ label: String) -> Bool {
        !label.isEmpty && !label.hasPrefix(".") && label.utf8.allSatisfy { byte in
            switch byte {
            case UInt8(ascii: "a")...UInt8(ascii: "z"), UInt8(ascii: "A")...UInt8(ascii: "Z"),
                UInt8(ascii: "0")...UInt8(ascii: "9"), UInt8(ascii: "."), UInt8(ascii: "-"),
                UInt8(ascii: "_"):
                return true
            default: return false
            }
        }
    }
}
