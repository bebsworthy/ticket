import AppKit
import Core
import MenubarUI
import ServiceManagement

// `Ticket.app` in the menu bar (TCK-s5yr). Without arguments: the app.

func refuse(_ message: String) -> Never {
    FileHandle.standardError.write(Data("TicketMenubar: \(message)\n".utf8))
    exit(1)
}

let environment = ProcessInfo.processInfo.environment
let config: AppConfig
do {
    config = try AppConfig.resolve(
        environment: environment, home: FileManager.default.homeDirectoryForCurrentUser)
} catch { refuse("\(error)") }

// For the uninstall recipe: only the app itself can take itself off macOS's
// list of login items.
if CommandLine.arguments.dropFirst().first == "--unregister-login-item" {
    if config.isHermetic { exit(0) }
    if SMAppService.mainApp.status != .notRegistered, SMAppService.mainApp.status != .notFound {
        do { try SMAppService.mainApp.unregister() } catch { refuse(error.localizedDescription) }
    }
    exit(0)
}

// Held until the process ends.
guard let instance = InstanceLock.acquire(config.lockFile) else {
    refuse("already running")
}

TicketApp.model = AppModel(config: config, loginItem: LoginItems.make(config))
TicketApp.main()
withExtendedLifetime(instance) {}
