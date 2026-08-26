<script lang="ts">
  // ThemeChip — a theme pill; color comes from the theme row when the
  // registry carries one, else the muted token. The label defaults to the
  // slug (the stable identity); the board passes the registry NAME so a
  // rename (SSE theme event -> /api/themes refetch) is visible on cards
  // immediately — the slug stays in the tooltip as the identity.
  let {
    slug,
    label = undefined,
    color = null,
  }: { slug: string; label?: string; color?: string | null } = $props();
</script>

<span
  class="chip"
  data-testid="theme-chip"
  data-slug={slug}
  title={slug}
  style={color ? `border-color: ${color}; color: ${color}` : ""}
>
  {label ?? slug}
</span>

<style>
  .chip {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: inline-block;
    font-size: var(--tk-font-size-sm);
    line-height: 1;
    max-width: 12rem;
    overflow: hidden;
    padding: 3px 8px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
