<script lang="ts">
  // Lightbox (TCK-hg07, extracted from AssetsPanel's TCK-0088 hand-rolled
  // one): a full-screen image preview. A click on the backdrop, Enter or
  // Escape closes it. The assets panel passes a meta line and an
  // "Open in new tab" href; markdown images (MarkdownView /
  // CommentableDoc) pass just the image. `referrerPolicy="no-referrer"`
  // matches the markdown renderer's images (a remote image the viewer
  // chose to load is fetched with no Referer here too).
  let {
    src,
    alt = "",
    label,
    meta,
    openHref,
    testid = "lightbox",
    surface = false,
    onClose,
  }: {
    src: string;
    alt?: string;
    /** The dialog's accessible name (defaults to the alt text). */
    label?: string;
    /** Optional caption line under the image. */
    meta?: string;
    /** Optional "Open in new tab" target. */
    openHref?: string;
    testid?: string;
    /** Paint the theme surface behind the image (a transparent diagram
     * would vanish into the dark backdrop). */
    surface?: boolean;
    onClose: () => void;
  } = $props();

  let dialog: HTMLElement | undefined = $state();
  $effect(() => {
    dialog?.focus();
  });
</script>

<div
  bind:this={dialog}
  class="lightbox"
  role="dialog"
  aria-modal="true"
  aria-label={label ?? (alt === "" ? "image preview" : `${alt} preview`)}
  tabindex="-1"
  data-testid={testid}
  onclick={(event) => {
    if (event.currentTarget === event.target) onClose();
  }}
  onkeydown={(event) => {
    if (event.key !== "Enter" && event.key !== "Escape") return;
    // Consumed: the detail route's Esc-to-board must not also fire.
    event.preventDefault();
    onClose();
  }}
>
  <img {src} {alt} class:surface referrerpolicy="no-referrer" />
  {#if meta}<p class="lb-meta mono">{meta}</p>{/if}
  {#if openHref}<a class="lb-open" href={openHref} target="_blank" rel="noopener">Open in new tab</a>{/if}
</div>

<style>
  .lightbox {
    position: fixed;
    inset: 0;
    background: rgb(0 0 0 / 78%);
    display: grid;
    place-items: center;
    z-index: 60;
    cursor: zoom-out;
  }
  .lightbox img {
    max-width: 92vw;
    max-height: 82vh;
    display: block;
  }
  .lightbox img.surface {
    background: var(--tk-surface);
    padding: var(--tk-space-3);
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .lb-meta {
    color: #eee;
    margin-top: 0.5rem;
  }
  .lb-open {
    color: #9cf;
    margin-top: 0.25rem;
  }
</style>
