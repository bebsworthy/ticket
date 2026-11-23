import Core
import SwiftUI

/// The menu model as native menu items.
public struct MenuContent: View {
    private let model: MenuModel
    private let perform: @MainActor (MenuAction) -> Void

    public init(_ model: MenuModel, perform: @escaping @MainActor (MenuAction) -> Void) {
        self.model = model
        self.perform = perform
    }

    public var body: some View {
        ForEach(model.sections) { section in
            if section.id != model.sections.first?.id { Divider() }
            // Not a `Section`: two in a row get two separators between them.
            if let title = section.title { Text(title) }
            items(section)
        }
    }

    private func items(_ section: MenuSection) -> some View {
        ForEach(section.items) { item in
            switch item.kind {
            case .text(let title):
                Text(title)
            case .action(let title, let action, let shortcut):
                if let shortcut {
                    Button(title) { perform(action) }
                        .keyboardShortcut(KeyEquivalent(shortcut), modifiers: .command)
                } else {
                    Button(title) { perform(action) }
                }
            }
        }
    }
}
