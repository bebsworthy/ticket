import AppKit
import Core
import MenubarUI
import SwiftUI

// menubar-render ICON_DIR OUT_DIR
//
// Draws the status icons, the settings window and the menu offscreen to PNGs,
// to look at. Touches no launchd, no settings and no server.

setvbuf(stdout, nil, _IOLBF, 0)
guard CommandLine.arguments.count == 3 else {
    print("usage: menubar-render ICON_DIR OUT_DIR")
    exit(1)
}
let icons = IconSet(directory: URL(fileURLWithPath: CommandLine.arguments[1]))
let output = URL(fileURLWithPath: CommandLine.arguments[2])
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
_ = NSApplication.shared

@MainActor
func save(_ view: some View, _ name: String, scale: CGFloat, dark: Bool) throws {
    let host = NSHostingView(rootView: view.environment(\.colorScheme, dark ? .dark : .light))
    let appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
    host.appearance = appearance
    host.frame = NSRect(origin: .zero, size: host.fittingSize)
    let window = NSWindow(
        contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.appearance = appearance
    window.contentView = host
    for _ in 0..<5 { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
    host.layoutSubtreeIfNeeded()
    let size = host.bounds.size
    guard let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(size.width * scale), pixelsHigh: Int(size.height * scale),
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
    else { return }
    bitmap.size = size
    host.cacheDisplay(in: host.bounds, to: bitmap)
    let file = output.appendingPathComponent(name)
    try bitmap.representation(using: .png, properties: [:])?.write(to: file)
    print(file.path)
}

// MARK: - Samples

let path = "/Users/ada/.cargo/bin/ticket"
let inbox = Inbox(
    projects: [
        .init(code: "TCK", open: 12, doing: 2, toDecide: 3), .init(code: "KITE", open: 4, doing: 0, toDecide: 9),
        .init(code: "OLD", error: "project root is missing"),
    ],
    questions: [
        .init(project: "TCK", id: "q-1", text: "Which cache should we use for the search index when the disk is nearly full?"),
        .init(project: "TCK", id: "q-2", text: "Keep the old export?"),
        .init(project: "TCK", id: "q-3", text: "Ship without the migration?"),
    ] + (4...12).map { .init(project: "KITE", id: "q-\($0)", text: "Kite question \($0)") })

func sample(_ state: ServerState, _ inbox: InboxState = .unknown) -> Snapshot {
    Snapshot(state: state, inbox: inbox, binary: .found(path))
}
func own(stale: Bool = false, changed: Bool = false) -> ServerState {
    .running(Running(owner: .own(pid: 1), port: 7878, stale: stale, settingsChanged: changed))
}
let decide = InboxState.known(inbox, problem: nil)
let samples: [(String, Snapshot)] = [
    ("running", sample(own(), .known(Inbox(), problem: nil))), ("needs you", sample(own(), decide)),
    ("99+", sample(own(), .known(Inbox(projects: [.init(code: "A", toDecide: 140)]), problem: nil))),
    ("stale", sample(own(stale: true))), ("busy", sample(.starting(recovering: false))),
    ("stopped", sample(.stopped)), ("failed", sample(.failed(.portInUse(port: 7878)))),
]

/// A strip of menu bar, as macOS tints it.
struct Bar: View {
    let dark: Bool
    let highlighted: Bool

    var body: some View {
        HStack(spacing: 4) {
            ForEach(samples, id: \.0) { sample in
                HStack(spacing: 3) { StatusLabel(StatusAppearance(sample.1), icons: icons) }
                    .font(.system(size: 13))
                    .foregroundStyle(highlighted || dark ? Color.white : Color.black)
                    .padding(.horizontal, 6)
                    .frame(height: 24)
                    .background(highlighted ? Color.accentColor : .clear, in: RoundedRectangle(cornerRadius: 5))
            }
        }
        .padding(.horizontal, 8)
        .background(dark ? Color(white: 0.14) : Color(white: 0.93))
    }
}

/// The menu's items as a list: what the model says, not how AppKit draws it.
struct MenuList: View {
    let model: MenuModel

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(model.sections) { section in
                if section.id != model.sections.first?.id { Divider().padding(.vertical, 5) }
                if let title = section.title {
                    Text(title).font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                        .padding(.vertical, 2)
                }
                ForEach(section.items) { item in
                    switch item.kind {
                    case .text(let title):
                        Text(title).foregroundStyle(.secondary).frame(height: 22)
                    case .action(let title, _, let shortcut):
                        HStack(spacing: 24) {
                            Text(title)
                            Spacer()
                            if let shortcut { Text("⌘\(String(shortcut).uppercased())").foregroundStyle(.secondary) }
                        }
                        .frame(height: 22)
                    }
                }
            }
        }
        .font(.system(size: 13))
        .padding(10)
        .frame(width: 400)
        .fixedSize()
        .background(Color(nsColor: .windowBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
        .padding(6)
    }
}

struct Menus: View {
    let shown: [Snapshot]

    var body: some View {
        HStack(alignment: .top) {
            ForEach(0..<shown.count, id: \.self) { index in
                MenuList(model: MenuModel(shown[index], stopOnQuit: index == 1))
            }
        }
        .padding(8)
        .background(Color(nsColor: .underPageBackgroundColor))
    }
}

struct Preview: LoginItem {
    let status: LoginItemStatus
    func set(_ on: Bool) throws {}
    func openSystemSettings() {}
}

@MainActor
func settings(_ status: LoginItemStatus, _ snapshot: Snapshot) throws -> some View {
    let root = URL(fileURLWithPath: NSTemporaryDirectory())
        .appendingPathComponent("menubar-render-\(UUID().uuidString)")
    var config = AppConfig.standard(home: root)
    config.settingsFile = root.appendingPathComponent("settings.plist")
    config.isHermetic = true
    let model = AppModel(config: config, loginItem: Preview(status: status))
    model.show(snapshot)
    try? FileManager.default.removeItem(at: root)
    return SettingsView(model).background(Color(nsColor: .windowBackgroundColor))
}

for dark in [false, true] {
    let theme = dark ? "dark" : "light"
    for scale in [CGFloat(1), 2] {
        for highlighted in [false, true] {
            try save(
                Bar(dark: dark, highlighted: highlighted),
                "icons-\(theme)\(highlighted ? "-highlighted" : "")@\(Int(scale))x.png", scale: scale, dark: dark)
        }
    }
    try save(Bar(dark: dark, highlighted: false), "icons-\(theme)@8x.png", scale: 8, dark: dark)
    var changed = sample(own(changed: true), decide)
    changed.startsAtLogin = true
    try save(
        Menus(shown: [
            sample(own(stale: true), decide), sample(own(), .known(Inbox(projects: [.init(code: "TCK", open: 1, doing: 0, toDecide: 0)]), problem: "timed out")),
        ]), "menu-running-\(theme).png", scale: 2, dark: dark)
    try save(
        Menus(shown: [
            sample(.stopped), sample(.starting(recovering: true)), sample(.failed(.crashed(exit: .code(1), log: "port 7878 is already in use on 127.0.0.1", loop: true))),
            sample(.running(Running(owner: .foreign, port: 7878)), .unsupported),
        ]), "menu-states-\(theme).png", scale: 2, dark: dark)
    try save(try settings(.off, sample(.stopped)), "settings-\(theme).png", scale: 2, dark: dark)
    try save(try settings(.needsApproval, changed), "settings-changed-\(theme).png", scale: 2, dark: dark)
    var missing = sample(.failed(.binaryMissing(nil)))
    missing.binary = .missing(nil)
    try save(
        try settings(.unavailable("Install the app first: just install-menubar"), missing),
        "settings-missing-\(theme).png", scale: 2, dark: dark)
}
