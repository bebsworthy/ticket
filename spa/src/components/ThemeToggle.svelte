<script lang="ts">
  // ThemeToggle (P4, TCK-0036): ◐ flips light/dark. The state, storage,
  // and first-visit OS preference live in lib/theme.svelte.ts (lifted
  // there in TCK-0055 so the palette's "toggle dark mode" command drives
  // the SAME switch) — this button is one view of it.
  import { theme, toggleTheme } from "../lib/theme.svelte.ts";
</script>

<button
  type="button"
  class="theme-toggle"
  data-testid="theme-toggle"
  onclick={toggleTheme}
  aria-label="toggle dark mode"
  title="light / dark"
>
  {theme.mode === "dark" ? "☾" : "☀"}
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
