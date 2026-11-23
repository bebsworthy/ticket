<script lang="ts">
  // The product's mark: the menu bar ticket (TCK-s5yr's
  // `menubar-running.svg`, also `public/favicon.svg`) in the accent colour.
  // Decorative — whatever it sits in has the words.
  let { size = 18 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 18 18" aria-hidden="true" data-testid="ticket-mark">
  <path
    fill-rule="evenodd"
    d="M2.5 4H15.5A1.5 1.5 0 0 1 17 5.5V7.2A1.8 1.8 0 0 0 17 10.8V12.5A1.5 1.5 0 0 1 15.5 14H2.5A1.5 1.5 0 0 1 1 12.5V10.8A1.8 1.8 0 0 0 1 7.2V5.5A1.5 1.5 0 0 1 2.5 4ZM5.3 6.2a.6 .6 0 0 1 1.2 0v.4a.6 .6 0 0 1-1.2 0zM5.3 8.8a.6 .6 0 0 1 1.2 0v.4a.6 .6 0 0 1-1.2 0zM5.3 11.4a.6 .6 0 0 1 1.2 0v.4a.6 .6 0 0 1-1.2 0z"
  />
</svg>

<style>
  svg {
    display: block;
    fill: var(--tk-accent);
    flex: none;
  }
</style>
