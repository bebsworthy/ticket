<script lang="ts">
  // ThemeToggle (P4, TCK-0036; tri-state since TCK-0100): a three-way
  // segmented choice — System / Light / Dark — instead of a button that
  // showed the CURRENT mode (so a click's effect was a guess). The state,
  // storage, and the live OS following live in lib/theme.svelte.ts
  // (lifted there in TCK-0055 so the palette's theme commands drive the
  // SAME switch) — this control is one view of it. Radio semantics: the
  // pressed segment is the active mode; arrows move between segments.
  import { THEME_MODES, setThemeMode, theme, type ThemeMode } from "../lib/theme.svelte.ts";

  const GLYPH: Record<ThemeMode, string> = { system: "◐", light: "☀", dark: "☾" };
  const LABEL: Record<ThemeMode, string> = {
    system: "System theme (follows the OS)",
    light: "Light theme",
    dark: "Dark theme",
  };

  function onKeydown(event: KeyboardEvent): void {
    if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
    event.preventDefault();
    const index = THEME_MODES.indexOf(theme.mode);
    const delta = event.key === "ArrowRight" ? 1 : -1;
    const next = THEME_MODES[(index + delta + THEME_MODES.length) % THEME_MODES.length]!;
    setThemeMode(next);
    (event.currentTarget as HTMLElement)
      .querySelector<HTMLButtonElement>(`[data-mode="${next}"]`)
      ?.focus();
  }
</script>

<div
  class="theme-toggle"
  role="radiogroup"
  aria-label="Theme"
  tabindex="-1"
  data-testid="theme-toggle"
  data-mode={theme.mode}
  onkeydown={onKeydown}
>
  {#each THEME_MODES as mode (mode)}
    <button
      type="button"
      role="radio"
      class="seg"
      class:on={theme.mode === mode}
      aria-checked={theme.mode === mode}
      aria-label={LABEL[mode]}
      title={LABEL[mode]}
      tabindex={theme.mode === mode ? 0 : -1}
      data-mode={mode}
      data-testid={`theme-mode-${mode}`}
      onclick={() => setThemeMode(mode)}
    >
      <span aria-hidden="true">{GLYPH[mode]}</span>
    </button>
  {/each}
</div>

<style>
  .theme-toggle {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: inline-flex;
    overflow: hidden;
  }
  .seg {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    line-height: 1.4;
    padding: 2px 7px;
  }
  .seg + .seg {
    border-left: 1px solid var(--tk-border);
  }
  .seg:hover {
    color: var(--tk-text);
  }
  .seg.on {
    background: color-mix(in srgb, var(--tk-accent) 16%, var(--tk-surface));
    color: var(--tk-text);
  }
  .seg:focus-visible {
    outline-offset: -2px;
  }
</style>
