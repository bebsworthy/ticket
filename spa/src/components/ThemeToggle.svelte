<script lang="ts">
  // ThemeToggle (P4, TCK-0036): ◐ flips light/dark. The state, storage,
  // and first-visit OS preference live in lib/theme.svelte.ts (lifted
  // there in TCK-0055 so the palette's "toggle dark mode" command drives
  // the SAME switch) — this button is one view of it.
  import { theme, toggleTheme } from "../lib/theme.svelte.ts";
</script>

<button
  type="button"
  class="tk-btn tk-btn-secondary theme-toggle"
  data-testid="theme-toggle"
  onclick={toggleTheme}
  aria-label="toggle dark mode"
  title="light / dark"
>
  {theme.mode === "dark" ? "☾" : "☀"}
</button>

<style>
  /* TCK-0101: a secondary button (tokens.css) squared down to its glyph. */
  .theme-toggle {
    color: var(--tk-text-muted);
    padding: 2px 7px;
  }
  .theme-toggle:hover {
    color: var(--tk-text);
  }
</style>
