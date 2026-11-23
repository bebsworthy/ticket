import Foundation

/// What the human sets. "Start the server at login" is not here: the plist's
/// location is that setting (`AgentFiles`), and "open at login" is macOS's
/// own login item.
public struct Settings: Sendable, Equatable {
    /// Quit also stops the server the app started. Off by default.
    public var stopOnQuit: Bool
    public var port: Int
    /// The absolute path of `ticket`; `nil` until found or chosen.
    public var binaryPath: String?
    /// Extra environment for the server, for a setup whose terminal exports
    /// something launchd does not have (`TICKET_ACTOR`, `TICKET_REGISTRY`).
    /// No UI: `defaults write dev.ticket.menubar serverEnvironment -dict …`.
    public var serverEnvironment: [String: String]

    public init(
        stopOnQuit: Bool = false, port: Int = AppConfig.standardPort, binaryPath: String? = nil,
        serverEnvironment: [String: String] = [:]
    ) {
        self.stopOnQuit = stopOnQuit
        self.port = port
        self.binaryPath = binaryPath
        self.serverEnvironment = serverEnvironment
    }

    public static func isValid(port: Int) -> Bool { (1...65535).contains(port) }

    /// What the human typed in the port field, or `nil` when it is no port.
    public static func port(fromText text: String) -> Int? {
        guard let port = Int(text.trimmingCharacters(in: .whitespaces)), isValid(port: port) else {
            return nil
        }
        return port
    }
}

/// Reads and writes `Settings` as a property list dictionary. Unknown keys
/// are kept and unusable values read as the default.
public enum SettingsCoding {
    public static let stopOnQuit = "stopServerWhenQuitting"
    public static let port = "port"
    public static let binaryPath = "binaryPath"
    public static let serverEnvironment = "serverEnvironment"

    public static func decode(_ values: [String: Any], defaultPort: Int) -> Settings {
        var settings = Settings(port: defaultPort)
        settings.stopOnQuit = values[stopOnQuit] as? Bool ?? false
        if let port = values[port] as? Int, Settings.isValid(port: port) { settings.port = port }
        if let path = values[binaryPath] as? String, path.hasPrefix("/") { settings.binaryPath = path }
        settings.serverEnvironment = values[serverEnvironment] as? [String: String] ?? [:]
        return settings
    }
}

/// Where settings live. Used from the main thread only.
public protocol SettingsStore: AnyObject {
    func load() -> Settings
    func save(_ settings: Settings) throws
}

/// The app's own user defaults.
public final class DefaultsSettingsStore: SettingsStore {
    private let defaults: UserDefaults
    private let defaultPort: Int

    public init(defaults: UserDefaults = .standard, defaultPort: Int) {
        self.defaults = defaults
        self.defaultPort = defaultPort
    }

    public func load() -> Settings {
        var values: [String: Any] = [:]
        for key in [
            SettingsCoding.stopOnQuit, SettingsCoding.port, SettingsCoding.binaryPath,
            SettingsCoding.serverEnvironment,
        ] {
            values[key] = defaults.object(forKey: key)
        }
        return SettingsCoding.decode(values, defaultPort: defaultPort)
    }

    public func save(_ settings: Settings) throws {
        defaults.set(settings.stopOnQuit, forKey: SettingsCoding.stopOnQuit)
        defaults.set(settings.port, forKey: SettingsCoding.port)
        defaults.set(settings.binaryPath, forKey: SettingsCoding.binaryPath)
    }
}

/// A property list file, for test runs.
public final class FileSettingsStore: SettingsStore {
    private let file: URL
    private let defaultPort: Int

    public init(file: URL, defaultPort: Int) {
        self.file = file
        self.defaultPort = defaultPort
    }

    private var values: [String: Any] {
        guard let data = try? Data(contentsOf: file),
            let plist = try? PropertyListSerialization.propertyList(from: data, format: nil)
        else { return [:] }
        return plist as? [String: Any] ?? [:]
    }

    public func load() -> Settings { SettingsCoding.decode(values, defaultPort: defaultPort) }

    public func save(_ settings: Settings) throws {
        var values = self.values
        values[SettingsCoding.stopOnQuit] = settings.stopOnQuit
        values[SettingsCoding.port] = settings.port
        values[SettingsCoding.binaryPath] = settings.binaryPath
        let data = try PropertyListSerialization.data(fromPropertyList: values, format: .xml, options: 0)
        try FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: file, options: .atomic)
    }
}

public enum SettingsStores {
    public static func make(_ config: AppConfig) -> SettingsStore {
        if let file = config.settingsFile {
            return FileSettingsStore(file: file, defaultPort: config.defaultPort)
        }
        return DefaultsSettingsStore(defaultPort: config.defaultPort)
    }
}
