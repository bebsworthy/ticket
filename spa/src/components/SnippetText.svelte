<script lang="ts">
  // SnippetText (TCK-0095) — one search snippet with its `«…»` hits
  // rendered as <mark> (lib/snippet.ts splits; text nodes only, never
  // raw-HTML injection). Shared by every snippet surface: the palette's
  // jump rows and the similar panel's FTS rows.
  import { snippetSegments } from "../lib/snippet.ts";

  let { text }: { text: string } = $props();
  let segments = $derived(snippetSegments(text));
</script>

{#each segments as segment, index (index)}{#if segment.mark}<mark>{segment.text}</mark>{:else}{segment.text}{/if}{/each}

<style>
  /* The accent tint over the theme's own text color — the tokens flip
     with the theme, so both light and dark read without a second rule. */
  mark {
    background: color-mix(in srgb, var(--tk-accent) 22%, transparent);
    border-radius: 2px;
    color: var(--tk-text);
    font-weight: 600;
    padding: 0 1px;
  }
</style>
