import Core
import Foundation
import ServiceManagement

public enum LoginItemStatus: Sendable, Equatable {
    case off
    case on
    /// Registered, and macOS waits for the human's approval.
    case needsApproval
    /// Cannot be set here, and why.
    case unavailable(String)
}

/// "Open the menubar app at login". macOS owns the setting, so it is read
/// back every time and never stored.
@MainActor
public protocol LoginItem {
    var status: LoginItemStatus { get }
    func set(_ on: Bool) throws
    func openSystemSettings()
}

@MainActor
public enum LoginItems {
    /// Only an installed app registers: macOS would keep the path of a build
    /// directory. A hermetic run never does.
    public static func make(_ config: AppConfig, bundle: Bundle = .main) -> LoginItem {
        if config.isHermetic { return NoLoginItem(reason: "Not available in a test run") }
        let parent = bundle.bundleURL.resolvingSymlinksInPath().deletingLastPathComponent().path
        let homes = ["/Applications", FileManager.default.homeDirectoryForCurrentUser.path + "/Applications"]
        guard bundle.bundleIdentifier == AppConfig.bundleIdentifier, homes.contains(parent) else {
            return NoLoginItem(reason: "Install the app first: just install-menubar")
        }
        return AppLoginItem()
    }
}

struct AppLoginItem: LoginItem {
    var status: LoginItemStatus {
        switch SMAppService.mainApp.status {
        case .enabled: return .on
        case .requiresApproval: return .needsApproval
        // "Not found" is also what a never registered app reads as.
        case .notRegistered, .notFound: return .off
        @unknown default: return .off
        }
    }

    func set(_ on: Bool) throws {
        if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
    }

    func openSystemSettings() { SMAppService.openSystemSettingsLoginItems() }
}

struct NoLoginItem: LoginItem {
    let reason: String
    var status: LoginItemStatus { .unavailable(reason) }
    func set(_ on: Bool) throws {}
    func openSystemSettings() {}
}
