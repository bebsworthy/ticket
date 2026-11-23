import AppKit
import Core
import SwiftUI

/// The status images: vector, drawn by AppKit at the screen's scale, and
/// templates, so macOS tints them for the menu bar and for highlighting.
@MainActor
public struct IconSet {
    public static let size = NSSize(width: 18, height: 18)
    private let images: [StatusIcon: NSImage]

    public init(directory: URL?) {
        var images: [StatusIcon: NSImage] = [:]
        for icon in StatusIcon.allCases {
            let file = directory?.appendingPathComponent("\(icon.rawValue).svg")
            // A bundle without its icons still has to be clickable.
            let image = file.flatMap { NSImage(contentsOf: $0) }
                ?? NSImage(systemSymbolName: "ticket", accessibilityDescription: nil)
                ?? NSImage(size: Self.size)
            image.size = Self.size
            image.isTemplate = true
            images[icon] = image
        }
        self.images = images
    }

    public func image(_ icon: StatusIcon) -> NSImage { images[icon] ?? NSImage(size: Self.size) }
}

/// The status item's label: the icon, and the count beside it.
public struct StatusLabel: View {
    private let appearance: StatusAppearance
    private let icons: IconSet

    public init(_ appearance: StatusAppearance, icons: IconSet) {
        self.appearance = appearance
        self.icons = icons
    }

    public var body: some View {
        Group {
            Image(nsImage: icons.image(appearance.icon))
            if let badge = appearance.badge { Text(badge).monospacedDigit() }
        }
        .accessibilityLabel(appearance.accessibilityLabel)
    }
}

/// The tooltip and the VoiceOver label of the status item. `MenuBarExtra` has
/// no tooltip and drops its label's accessibility modifiers, so they go on
/// the status bar button, found through public classes only. Without a
/// button nothing is set and the menu's first line still says the state.
@MainActor
public enum StatusItemHints {
    public static func apply(_ appearance: StatusAppearance) {
        guard let button else { return }
        if button.toolTip != appearance.tooltip { button.toolTip = appearance.tooltip }
        // The cell is what VoiceOver sees; a label on the button is ignored.
        button.cell?.setAccessibilityLabel(appearance.accessibilityLabel)
    }

    private static var button: NSStatusBarButton? {
        for window in NSApplication.shared.windows {
            if let button = window.contentView.flatMap(find) { return button }
        }
        return nil
    }

    private static func find(in view: NSView) -> NSStatusBarButton? {
        if let button = view as? NSStatusBarButton { return button }
        for child in view.subviews {
            if let button = find(in: child) { return button }
        }
        return nil
    }
}
