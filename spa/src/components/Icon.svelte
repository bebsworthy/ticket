<script lang="ts" module>
  // The shell's icons: one line style in the current color, 16px.
  // Decorative: whatever holds one has the words.
  const rect = (x: number, y: number, w: number, h: number, r: number): string =>
    `M${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}h${2 * r - w}a${r} ${r} 0 0 1 ${-r} ${-r}v${2 * r - h}a${r} ${r} 0 0 1 ${r} ${-r}z`;
  const circle = (x: number, y: number, r: number): string =>
    `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0z`;

  const ICONS = {
    fold: rect(2, 2.5, 12, 11, 1.5) + "M6.2 2.5v11",
    menu: "M2.5 4.2h11M2.5 8h11M2.5 11.8h11",
    plus: "M8 3v10M3 8h10",
    search: circle(7, 7, 4.2) + "M10.2 10.2L14 14",
    questions: "M2 3.2h12v8H7l-3 2.6v-2.6H2zM6.6 6.1c.2-1.3 2.8-1.2 2.7.2 0 .9-1.3.9-1.3 1.8M8 9.6v.1",
    board: rect(2, 2.5, 3.2, 11, 1) + rect(6.4, 2.5, 3.2, 7.5, 1) + rect(10.8, 2.5, 3.2, 9.5, 1),
    list: "M5.5 4h8.5M5.5 8h8.5M5.5 12h8.5M2.2 4h.6M2.2 8h.6M2.2 12h.6",
    timeline: "M2 4h5M5 8h6M9 12h5",
    streams: rect(1.5, 2, 5, 3.6, 1) + rect(9.5, 2, 5, 3.6, 1) + rect(5.5, 10.4, 5, 3.6, 1) + "M4 5.6v2.2h8V5.6M8 7.8v2.6",
    themes: "M2 7.2V2.5h4.7l7 7-4.6 4.6z" + circle(4.9, 5.3, 0.7),
    activity: "M1.5 8.6h3l2-5.4 3 9.6 2-4.2h3",
    docs: "M3.5 2h6l3 3v9h-9zM9.5 2v3h3M5.6 8h4.8M5.6 10.6h4.8",
    help: "M6 6c.2-2 4.2-1.9 4 .4 0 1.4-2 1.4-2 2.9M8 12v.1",
    color: circle(8, 8, 2.6) + "M8 1.6v1.6M8 12.8v1.6M1.6 8h1.6M12.8 8h1.6",
    check: "M3.2 8.6l3.1 3 6.4-7.2",
    down: "M4.5 6.5L8 10l3.5-3.5",
    right: "M6.5 4.5L10 8l-3.5 3.5",
    left: "M9.5 4.5L6 8l3.5 3.5",
    download: "M8 2.5v7.5M4.8 7L8 10.2 11.2 7M3 13.2h10",
    close: "M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6",
  } as const;
  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  let { name, size = 16 }: { name: IconName; size?: number } = $props();
</script>

<svg viewBox="0 0 16 16" width={size} height={size} aria-hidden="true" focusable="false">
  {#if name === "timeline"}<path d="M2 14.5V1.5" opacity=".35" />{/if}
  <path d={ICONS[name]} />
</svg>

<style>
  svg {
    display: block;
    fill: none;
    flex: none;
    stroke: currentcolor;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-width: 1.4;
  }
</style>
