import AppKit
import Combine
import Core
import MenubarUI
import SwiftUI

struct TicketApp: App {
    /// Set before `main()`.
    @MainActor static var model: AppModel?
    @MainActor private static let icons = IconSet(directory: Bundle.main.resourceURL)

    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    var body: some Scene {
        MenuBarExtra {
            if let model = Self.model { LiveMenu(model: model) }
        } label: {
            if let model = Self.model { LiveLabel(model: model, icons: Self.icons) }
        }
        .menuBarExtraStyle(.menu)
    }
}

private struct LiveMenu: View {
    @ObservedObject var model: AppModel
    var body: some View { MenuContent(model.menu) { model.perform($0) } }
}

private struct LiveLabel: View {
    @ObservedObject var model: AppModel
    let icons: IconSet
    var body: some View { StatusLabel(model.appearance, icons: icons) }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    /// Longer than the engine's own bounds, for what they do not cover.
    private nonisolated static let quitLimit: TimeInterval = 15
    private var subscriptions: Set<AnyCancellable> = []
    private var isQuitting = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        guard let model = TicketApp.model else { return }
        // `objectWillChange` style: the value is passed, not read back.
        model.$snapshot
            .map { StatusAppearance($0) }
            .removeDuplicates()
            .receive(on: RunLoop.main)
            .sink { StatusItemHints.apply($0) }
            .store(in: &subscriptions)
        NSWorkspace.shared.notificationCenter.publisher(for: NSWorkspace.didWakeNotification)
            .sink { _ in MainActor.assumeIsolated { model.refresh(reconnect: true) } }
            .store(in: &subscriptions)
        NotificationCenter.default.publisher(for: NSMenu.didBeginTrackingNotification)
            .sink { _ in
                MainActor.assumeIsolated {
                    StatusItemHints.apply(model.appearance)
                    model.refresh()
                }
            }
            .store(in: &subscriptions)
        model.begin()
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        if let model = TicketApp.model { SettingsWindow.appBecameActive(model) }
    }

    /// Opened again while running: there is no Dock icon, so show something.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        TicketApp.model?.perform(.settings)
        return false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let model = TicketApp.model, model.settings.stopOnQuit else { return .terminateNow }
        guard !isQuitting else { return .terminateLater }
        isQuitting = true
        Task {
            await model.shutdown()
            NSApplication.shared.reply(toApplicationShouldTerminate: true)
        }
        // Whatever holds the main thread, quitting ends.
        Task.detached {
            try? await Task.sleep(nanoseconds: UInt64(Self.quitLimit * 1_000_000_000))
            exit(0)
        }
        return .terminateLater
    }
}
