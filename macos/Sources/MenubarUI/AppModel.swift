import AppKit
import Combine
import Core

/// What the UI shows and does: the engine's snapshots, the settings, and the
/// login item. Everything slow happens in the engine or in `Binary`, off the
/// main thread.
@MainActor
public final class AppModel: ObservableObject {
    public let config: AppConfig
    @Published public private(set) var snapshot = Snapshot()
    @Published public private(set) var settings: Settings

    /// The port field's text; a port only once applied.
    @Published var portText: String
    @Published private(set) var loginItemStatus: LoginItemStatus
    @Published private(set) var isBusy = false
    // What went wrong last, beside the control it belongs to.
    @Published private(set) var serverLoginProblem: String?
    @Published private(set) var appLoginProblem: String?
    @Published private(set) var portProblem: String?
    @Published private(set) var binaryProblem: String?
    @Published private(set) var settingsProblem: String?

    private let engine: Engine
    private let store: SettingsStore
    private let loginItem: LoginItem
    private var observer: Task<Void, Never>?

    public init(config: AppConfig, loginItem: LoginItem) {
        self.config = config
        self.loginItem = loginItem
        store = SettingsStores.make(config)
        let settings = store.load()
        self.settings = settings
        portText = String(settings.port)
        loginItemStatus = loginItem.status
        engine = Engine(config: config, settings: settings)
    }

    /// Start observing. Starts no server.
    public func begin() {
        guard observer == nil else { return }
        let engine = self.engine
        observer = Task { [weak self] in
            let snapshots = await engine.snapshots()
            await engine.run()
            for await snapshot in snapshots { self?.show(snapshot) }
        }
    }

    /// The snapshot to show; also how a preview gets one.
    public func show(_ snapshot: Snapshot) {
        if snapshot != self.snapshot { self.snapshot = snapshot }
        // Found by itself: kept, so that it stays the same one.
        if settings.binaryPath == nil, case .found(let path) = snapshot.binary {
            settings.binaryPath = path
            save()
        }
    }

    public var appearance: StatusAppearance { StatusAppearance(snapshot) }
    public var menu: MenuModel { MenuModel(snapshot, stopOnQuit: settings.stopOnQuit) }

    /// Look again: the menu opened, or the Mac woke up.
    public func refresh(reconnect: Bool = false) {
        let engine = self.engine
        Task { await engine.refresh(reconnect: reconnect) }
    }

    // MARK: - The menu

    public func perform(_ action: MenuAction) {
        let engine = self.engine
        switch action {
        case .start: Task { await engine.start() }
        case .stop: Task { await engine.stop() }
        case .restart: Task { await engine.restart() }
        case .open(let url): NSWorkspace.shared.open(url)
        case .showLog: showLog()
        case .settings: SettingsWindow.show(self)
        case .quit:
            // From the run loop itself: `terminateLater` waits in a nested
            // loop, which serves no main-queue block when it is inside one.
            RunLoop.main.perform { MainActor.assumeIsolated { NSApplication.shared.terminate(nil) } }
        }
    }

    private func showLog() {
        let log = LogFile(config.logFile)
        let exists = { (file: URL) in FileManager.default.fileExists(atPath: file.path) }
        for file in [log.url, log.previous] where exists(file) {
            NSWorkspace.shared.open(file)
            return
        }
        NSWorkspace.shared.open(config.logDirectory)
    }

    /// Ends the engine, with the server when the setting says so.
    public func shutdown() async { await engine.shutdown(stopServer: settings.stopOnQuit) }

    // MARK: - Settings

    private func save() {
        do {
            try store.save(settings)
            settingsProblem = nil
        } catch { settingsProblem = "The settings could not be saved: \(error.localizedDescription)" }
    }

    func setStopOnQuit(_ on: Bool) {
        settings.stopOnQuit = on
        save()
    }

    /// The window opened or came to the front: show what is, not what was.
    func reload() {
        loginItemStatus = loginItem.status
        refresh()
        guard let path = settings.binaryPath, !isBusy else { return }
        busy {
            let problem = await Binary.problem(at: path)
            if self.settings.binaryPath == path { self.binaryProblem = problem }
        }
    }

    func setStartsAtLogin(_ on: Bool) {
        busy {
            do {
                try await self.engine.setStartsAtLogin(on)
                self.serverLoginProblem = nil
            } catch { self.serverLoginProblem = error.localizedDescription }
        }
    }

    func setOpensAtLogin(_ on: Bool) {
        do {
            try loginItem.set(on)
            appLoginProblem = nil
        } catch { appLoginProblem = error.localizedDescription }
        loginItemStatus = loginItem.status
    }

    func openLoginItems() { loginItem.openSystemSettings() }

    var portIsEdited: Bool { portText.trimmingCharacters(in: .whitespaces) != String(settings.port) }

    func applyPort() {
        guard let port = Settings.port(fromText: portText) else {
            portProblem = "A port is a number from 1 to 65535"
            return
        }
        portProblem = nil
        portText = String(port)
        guard port != settings.port else { return }
        settings.port = port
        apply()
    }

    /// The open panel; `nil` when dismissed.
    func chooseBinary() {
        let panel = NSOpenPanel()
        panel.message = "Choose the ticket program"
        panel.canChooseDirectories = false
        panel.showsHiddenFiles = true
        // A Homebrew link stays the link, so it follows upgrades.
        panel.resolvesAliases = false
        if let path = settings.binaryPath {
            panel.directoryURL = URL(fileURLWithPath: path).deletingLastPathComponent()
        }
        guard panel.runModal() == .OK, let path = panel.url?.path else { return }
        useBinary(path)
    }

    /// Taken only when it is ticket.
    func useBinary(_ path: String) {
        busy {
            if let problem = await Binary.problem(at: path) {
                self.binaryProblem = problem
                return
            }
            self.binaryProblem = nil
            guard path != self.settings.binaryPath else { return }
            self.settings.binaryPath = path
            self.apply()
        }
    }

    private func apply() {
        save()
        let settings = self.settings
        busy {
            do { try await self.engine.update(settings) } catch {
                self.settingsProblem =
                    "The launchd file could not be updated: \(error.localizedDescription)"
            }
        }
    }

    private var running = 0

    private func busy(_ body: @escaping @MainActor () async -> Void) {
        running += 1
        isBusy = true
        Task {
            await body()
            running -= 1
            isBusy = running > 0
        }
    }
}
