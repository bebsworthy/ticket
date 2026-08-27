<script lang="ts">
  // ThemeToggle (P4, TCK-0036): ◐ flips light/dark by setting
  // [data-theme] on <html>. Choice persists; the FIRST visit follows the
  // OS preference (tokens.css defines the dark roles — components only
  // ever read variables, so there is nothing per-component to branch).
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

  const initial = $state(stored() ?? (prefersDark() ? "dark" : "light"));
  apply(initial);

  let theme = $state<"light" | "dark">(initial);

  function toggle(): void {
    theme = theme === "dark" ? "light" : "dark";
    apply(theme);
    try {
      localStorage.setItem(KEY, theme);
    } catch {
      // private mode — the toggle still works in-memory
    }
  }
</script>

<button
  type="button"
  class="theme-toggle"
  data-testid="theme-toggle"
  onclick={toggle}
  aria-label="toggle dark mode"
  title="light / dark"
>
  {theme === "dark" ? "☾" : "☀"}
</button>

<style>
  .theme-toggle {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    line-height: 1;
    padding: 2px 7px;
  }
  .theme-toggle:hover {
    color: var(--tk-text);
  }
</style>
