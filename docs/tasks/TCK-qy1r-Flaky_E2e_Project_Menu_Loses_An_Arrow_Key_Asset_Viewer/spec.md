# Two flaky e2e tests: causes and fixes

## Project menu: the menu drops the key (a component fault)

Measured with an instrumented `focus()`: Bits UI mounts the menu's focus scope twice while it opens. The spread props of the content change when the "starting" transition status clears, one frame after the open, and the scope's watcher re-runs on that. Each mount schedules its own open auto-focus, one frame apart, and each of those focuses the content, then its first item. A key pressed between the two moves the focus to the second row, and the second auto-focus takes it back. The counts refresh has no part in it.

Contract (`ProjectSwitcher.svelte`):
- One open auto-focus per opening. A later one is prevented.
- A scope re-mounted while the menu is open does not hand the focus to the trigger. Closing still does.

Tests (`e2e/sidebar.spec.ts`):
- A key pressed the moment the first row has the focus is kept (deterministic: it is dispatched from the `focusin`).
- The focus stays on its row when the sidebar folds under the open menu (it re-mounts the scope too).
- The existing keyboard test is unchanged and passes 100 repeats.

## Asset viewer: the test adds up the wrong field (a test fault)

`Network.dataReceived` reports `encodedDataLength` late: a chunk's network bytes come with a later chunk's event, and after the viewer cancels the stream there is none. So the last chunk (65536 bytes; 1052134 - 65536 = 986598) is never counted, however long the test waits. `dataLength` is always what the page got. An event with 0 encoded bytes was also counted twice.

Contract (`e2e/asset-viewer.spec.ts`): sum both fields apart; wait for the transfer's end (canceled, on the same CDP session); the bytes delivered are at least 1 MiB; neither sum reaches 3 MiB.

## Asset viewer, "every kind previews": the next viewer is closed (a component fault)

Found by the 25 repeats (about 1.5% of the runs under load, at whichever kind came next). A Bits dialog closed within a frame or two of its opening registers its outside-press listener after it is gone (`afterSleep(1)`, not cancelled), for good. The press that opens the next viewer, even a second later, makes the old dialog call its `onOpenChange(false)`, and that closes the new one.

Contract (`AssetViewerDialog.svelte`): a destroyed viewer no longer calls `onClose`.
Test: a viewer closed from its own first focus does not close the next one (fails every time without the guard).
