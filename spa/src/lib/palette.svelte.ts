// Command-palette visibility (G2, TCK-0034): a runes module so ANY
// surface can pop it (⌘K from the shell, help-sheet links, future tests)
// while the component itself lives mounted under the shell.

export const palette = $state({ open: false });

export function togglePalette(): void {
  palette.open = !palette.open;
}

export function closePalette(): void {
  palette.open = false;
}
