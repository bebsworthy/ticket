// Color-scheme state (TCK-0055, tri-state since TCK-0100): ONE switch
// shared by the header's theme control and the palette's theme commands
// — independent copies would desync (the control's pressed state vs. the
// applied [data-theme]). The applied scheme is always "light" or "dark"
// on <html data-theme> (tokens.css defines the dark roles — components
// only ever read variables, so there is nothing per-component to branch).
//
// TCK-0100: the MODE is system / light / dark. "system" (the default —
// also what an absent or unknown stored value means) follows
// prefers-color-scheme LIVE: an OS switch re-applies without a reload.
// An explicit light/dark pins the scheme. The mode persists; the stored
// "light"/"dark" values from the two-state era stay valid as-is.
//
// The state lives on an object (not a bare exported primitive): Svelte 5
// module state is only visible to importers through MUTATION.
const KEY = "ticket.spa.theme";
const QUERY = "(prefers-color-scheme: dark)";

export type ThemeMode = "system" | "light" | "dark";
export type ColorScheme = "light" | "dark";

/** The three modes in control order (the header's segmented control). */
export const THEME_MODES: readonly ThemeMode[] = ["system", "light", "dark"];

function stored(): ThemeMode {
  try {
    const value = localStorage.getItem(KEY);
    return value === "dark" || value === "light" ? value : "system";
  } catch {
    return "system";
  }
}

function media(): MediaQueryList | null {
  // jsdom ships no matchMedia; browsers always do.
  return typeof matchMedia === "function" ? matchMedia(QUERY) : null;
}

/** The scheme `mode` resolves to right now. */
export function resolveScheme(mode: ThemeMode, prefersDark: boolean): ColorScheme {
  return mode === "system" ? (prefersDark ? "dark" : "light") : mode;
}

function apply(scheme: ColorScheme): void {
  document.documentElement.dataset.theme = scheme;
}

const initial = stored();

export const theme = $state<{ mode: ThemeMode; applied: ColorScheme }>({
  mode: initial,
  applied: resolveScheme(initial, media()?.matches ?? false),
});
apply(theme.applied);

// Live system following: only the "system" mode listens to the OS.
media()?.addEventListener?.("change", (event) => {
  if (theme.mode !== "system") return;
  theme.applied = event.matches ? "dark" : "light";
  apply(theme.applied);
});

/** Pick a mode (persisted; "system" re-reads the OS preference now). */
export function setThemeMode(mode: ThemeMode): void {
  theme.mode = mode;
  theme.applied = resolveScheme(mode, media()?.matches ?? false);
  apply(theme.applied);
  try {
    localStorage.setItem(KEY, mode);
  } catch {
    // private mode — the choice still works in-memory
  }
}

/** The palette's "Toggle dark mode": flip the APPLIED scheme to an
 * explicit mode (from "system" too — a toggle means "not this one"). */
export function toggleTheme(): void {
  setThemeMode(theme.applied === "dark" ? "light" : "dark");
}
