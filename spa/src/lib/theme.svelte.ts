// Light/dark theme state (TCK-0055): lifted verbatim from ThemeToggle so
// the header button and the palette's "toggle dark mode" command drive
// ONE switch — independent copies would desync (the button's icon vs.
// the applied [data-theme]). ◐ flips light/dark by setting [data-theme]
// on <html>; the choice persists, and the FIRST visit follows the OS
// preference (tokens.css defines the dark roles — components only ever
// read variables, so there is nothing per-component to branch).
//
// The mode lives on an object (not a bare exported primitive): Svelte 5
// module state is only visible to importers through MUTATION.
const KEY = "ticket.spa.theme";

function stored(): "light" | "dark" | null {
  try {
    const value = localStorage.getItem(KEY);
    return value === "dark" || value === "light" ? value : null;
  } catch {
    return null;
  }
}

function apply(value: "light" | "dark"): void {
  document.documentElement.dataset.theme = value;
}

function prefersDark(): boolean {
  // jsdom ships no matchMedia; browsers always do.
  return typeof matchMedia === "function" && matchMedia("(prefers-color-scheme: dark)").matches;
}

export const theme = $state<{ mode: "light" | "dark" }>({
  mode: stored() ?? (prefersDark() ? "dark" : "light"),
});
apply(theme.mode);

export function toggleTheme(): void {
  theme.mode = theme.mode === "dark" ? "light" : "dark";
  apply(theme.mode);
  try {
    localStorage.setItem(KEY, theme.mode);
  } catch {
    // private mode — the toggle still works in-memory
  }
}
