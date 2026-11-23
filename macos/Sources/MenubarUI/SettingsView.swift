import AppKit
import Core
import SwiftUI

public struct SettingsView: View {
    @ObservedObject private var model: AppModel

    public init(_ model: AppModel) { self.model = model }

    public var body: some View {
        Form {
            Section {
                Row {
                    Toggle("Start the ticket server at login", isOn: startsAtLogin)
                        .disabled(model.isBusy)
                    Problem(model.serverLoginProblem)
                }
                Row {
                    Toggle("Open the menubar app at login", isOn: opensAtLogin)
                        .disabled(!canOpenAtLogin)
                    loginItemNote
                    Problem(model.appLoginProblem)
                }
                Row {
                    Toggle("Stop the server when quitting the app", isOn: stopsOnQuit)
                    Note("Only a server started by this app or at login. One started in a terminal keeps running.")
                }
            }
            .toggleStyle(.checkbox)
            Section {
                LabeledContent("Port") {
                    HStack {
                        TextField("Port", text: $model.portText)
                            .labelsHidden()
                            .textFieldStyle(.roundedBorder)
                            .multilineTextAlignment(.trailing)
                            .frame(width: 72)
                            .onSubmit { model.applyPort() }
                        Button("Apply") { model.applyPort() }
                            .disabled(!model.portIsEdited)
                    }
                }
                Problem(model.portProblem)
                LabeledContent("Program") {
                    HStack {
                        Text(model.settings.binaryPath ?? "Not found")
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                            .help(model.settings.binaryPath ?? "")
                        Button("Choose…") { model.chooseBinary() }
                            .disabled(model.isBusy)
                    }
                }
                Problem(binaryProblem)
                if model.snapshot.state.running?.settingsChanged == true {
                    HStack {
                        Note("The running server still uses the old settings.")
                        Spacer()
                        Button("Restart server") { model.perform(.restart) }
                    }
                }
                Problem(model.settingsProblem)
            } header: {
                Text("Server")
            }
        }
        .formStyle(.grouped)
        .frame(width: 480)
        .fixedSize(horizontal: false, vertical: true)
    }

    // The boxes show what is, so a change that failed jumps back.
    private var startsAtLogin: Binding<Bool> {
        Binding(get: { model.snapshot.startsAtLogin }, set: { model.setStartsAtLogin($0) })
    }
    private var opensAtLogin: Binding<Bool> {
        Binding(
            get: { model.loginItemStatus == .on || model.loginItemStatus == .needsApproval },
            set: { model.setOpensAtLogin($0) })
    }
    private var stopsOnQuit: Binding<Bool> {
        Binding(get: { model.settings.stopOnQuit }, set: { model.setStopOnQuit($0) })
    }

    private var canOpenAtLogin: Bool {
        if case .unavailable = model.loginItemStatus { return false }
        return true
    }

    @ViewBuilder private var loginItemNote: some View {
        switch model.loginItemStatus {
        case .off, .on: EmptyView()
        case .unavailable(let reason): Note(reason)
        case .needsApproval:
            HStack {
                Note("macOS asks for your approval before this takes effect.")
                Spacer()
                Button("Open Login Items…") { model.openLoginItems() }
            }
        }
    }

    private var binaryProblem: String? {
        if let problem = model.binaryProblem { return problem }
        if case .missing(let path) = model.snapshot.binary, model.snapshot.state != .unknown {
            guard let path else { return "ticket was not found in the usual places: choose it" }
            return Failure.binaryMissing(path).reason
        }
        return nil
    }
}

/// A control and what there is to say about it.
private struct Row<Content: View>: View {
    private let content: Content
    init(@ViewBuilder _ content: () -> Content) { self.content = content() }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) { content }
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A quiet line under a control.
private struct Note: View {
    private let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(.callout)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// What went wrong with the control above, in words and with a sign.
private struct Problem: View {
    private let text: String?
    init(_ text: String?) { self.text = text }

    var body: some View {
        if let text {
            Label(text, systemImage: "exclamationmark.triangle.fill")
                .font(.callout)
                .foregroundStyle(.red)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// A plain window: SwiftUI's `Settings` scene does not come to the front for
/// an app without a Dock icon.
@MainActor
public enum SettingsWindow {
    private static var window: NSWindow?

    public static func show(_ model: AppModel) {
        let window = self.window ?? make(model)
        self.window = window
        model.reload()
        NSApplication.shared.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
    }

    private static func make(_ model: AppModel) -> NSWindow {
        let controller = NSHostingController(rootView: SettingsView(model))
        controller.sizingOptions = [.preferredContentSize]
        let window = ClosableWindow(contentViewController: controller)
        window.title = "Ticket settings"
        window.styleMask = [.titled, .closable]
        window.isReleasedWhenClosed = false
        window.center()
        return window
    }

    /// Coming back from System Settings, the approval may have changed.
    public static func appBecameActive(_ model: AppModel) {
        if window?.isVisible == true { model.reload() }
    }
}

/// Command-W and Escape close it: without a File menu nothing else does.
private final class ClosableWindow: NSWindow {
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let keys = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if keys == .command, event.charactersIgnoringModifiers == "w" {
            performClose(nil)
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    override func cancelOperation(_ sender: Any?) { performClose(sender) }
}
