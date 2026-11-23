## Agreed
A (Blue), picked by the human on 2026-11-23 from the [icon mockup, candidates A to C](assets/ticket-icons.html).

![App icon source, A (Blue) — agreed 2026-11-23](assets/app-icon.svg)

![Favicon source, A (Blue) — agreed 2026-11-23](assets/favicon.svg)

## As built
- **App icon:** `macos/Resources/AppIcon.svg` is drawn into `AppIcon.icns`, which is committed, so `just menubar` still needs only the Command Line Tools. `Info.plist` names it, `scripts/menubar.sh` copies it into the bundle.
- **`just icons`** redraws every raster (`AppIcon.icns`, `favicon.png`, `apple-touch-icon.png`) from the SVGs through `spa/scripts/render-icons.mjs`. Only someone editing an icon runs it.
- **Website:** `spa/public/favicon.svg` (its colour follows `prefers-color-scheme`), PNG and touch-icon fallbacks, and `TicketMark.svelte` (the menu bar ticket's path, `--tk-accent`) in the picker heading and in the header.
- **The header mark opens the project picker.** `/` still redirects to the last project when opened directly; the mark pushes a history state that says the picker was asked for, so Back and reload behave.

## Choices made by the agent, not ruled on
- At 16 and 32 px the tilted ticket was muddy, so those sizes use an upright variant:

  ![App icon at 32 px and smaller](assets/AppIcon-small.svg)
- The touch icon has no plate rim (iOS masks it itself).
- The wider header overflowed at 800 px, so the search field gives up its minimum width below 60rem.

SPEC 0.9.40 (§7). Contract unchanged: `MD_FMT_VERSION` 18, storage schema 21.
