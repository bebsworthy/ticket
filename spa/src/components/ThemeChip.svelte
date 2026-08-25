<script lang="ts">
  // ThemeChip — a theme pill; color comes from the theme row when the
  // registry carries one, else the muted token.
  let {
    slug,
    color = null,
  }: { slug: string; color?: string | null } = $props();
</script>

<span class="chip" data-testid="theme-chip" style={color ? `border-color: ${color}; color: ${color}` : ""}>
  {slug}
</span>

<style>
  .chip {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: inline-block;
    font-size: var(--tk-font-size-sm);
    line-height: 1;
    padding: 3px 8px;
    white-space: nowrap;
  }
</style>
