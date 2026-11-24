<script lang="ts">
  // ThemeToggle (P4, TCK-0036; tri-state since TCK-0100; a button with a
  // small menu since TCK-f5at) — the color theme: System / Light / Dark.
  // The state, storage, and the live OS following live in
  // lib/theme.svelte.ts (lifted there in TCK-0055 so the palette's theme
  // commands drive the SAME switch) — this control is one view of it.
  import { DropdownMenu } from "bits-ui";
  import { ownKeys } from "../lib/ownKeys.ts";
  import { THEME_MODES, setThemeMode, theme, type ThemeMode } from "../lib/theme.svelte.ts";
  import Icon from "./Icon.svelte";

  const LABEL: Record<ThemeMode, string> = {
    system: "System",
    light: "Light",
    dark: "Dark",
  };
  const name = $derived(`Color theme: ${LABEL[theme.mode]}`);
</script>

<DropdownMenu.Root>
  <DropdownMenu.Trigger
    type="button"
    class="tk-iconbtn"
    aria-label={name}
    title={name}
    data-testid="theme-toggle"
    data-mode={theme.mode}
  >
    <Icon name="color" />
  </DropdownMenu.Trigger>
  <DropdownMenu.Portal>
    <DropdownMenu.Content
      class="tk-menu"
      side="top"
      align="start"
      sideOffset={4}
      collisionPadding={8}
      strategy="fixed"
      preventScroll={false}
      loop
      data-own-keys
      data-testid="theme-menu"
      onkeydown={ownKeys}
    >
      <DropdownMenu.RadioGroup value={theme.mode} onValueChange={(mode) => setThemeMode(mode as ThemeMode)}>
        {#each THEME_MODES as mode (mode)}
          <DropdownMenu.RadioItem class="tk-menu-item" value={mode} data-testid={`theme-mode-${mode}`}>
            <span class="tk-menu-check">{#if theme.mode === mode}<Icon name="check" />{/if}</span>{LABEL[mode]}
          </DropdownMenu.RadioItem>
        {/each}
      </DropdownMenu.RadioGroup>
    </DropdownMenu.Content>
  </DropdownMenu.Portal>
</DropdownMenu.Root>
