// Theme colors (TCK-0100): the preset ramp the theme manager offers, and
// the two client-side assignment rules — pure, unit-tested, no fetches.
//
//   - a NEW theme created without a chosen color gets the least-used
//     preset (ties → ramp order), so the board's chips stay distinct
//     instead of N identical gray pills;
//   - "Assign colors" (an explicit button on the themes page — existing
//     data is never mutated on load) gives every UNCOLORED theme a
//     preset by the same rule, counting each assignment as it goes, so a
//     batch spreads across the ramp.
//
// The server needs nothing new: the color rides the existing create /
// rename bodies (themes are client-colored; the store just stores hex).

/** T3 (TCK-0036): an accessible categorical ramp (moved here from
 * Themes.svelte so the assignment rules share it). */
export const THEME_PRESETS: readonly string[] = [
  "#0969da", "#7aa2f7", "#1a7f37", "#bf8700",
  "#cf222e", "#8250df", "#57606a", "#0ea5a4",
];

/** `#rrggbb` (the only shape the swatch preview and the native picker
 * accept; the server validates for truth). */
export function isHexColor(value: string): boolean {
  return /^#[0-9a-fA-F]{6}$/.test(value);
}

/** Whether `value` is one of the presets (case-insensitive). */
export function isPreset(value: string): boolean {
  const lower = value.toLowerCase();
  return THEME_PRESETS.some((preset) => preset === lower);
}

function usage(colors: Iterable<string | null>): Map<string, number> {
  const counts = new Map(THEME_PRESETS.map((preset) => [preset, 0]));
  for (const color of colors) {
    const key = color?.toLowerCase();
    if (key !== undefined && counts.has(key)) counts.set(key, counts.get(key)! + 1);
  }
  return counts;
}

function leastUsed(counts: Map<string, number>): string {
  let best = THEME_PRESETS[0]!;
  for (const preset of THEME_PRESETS) {
    if (counts.get(preset)! < counts.get(best)!) best = preset;
  }
  return best;
}

/** The preset fewest `themes` already wear (ramp order breaks ties). */
export function leastUsedPreset(themes: ReadonlyArray<{ color: string | null }>): string {
  return leastUsed(usage(themes.map((theme) => theme.color)));
}

/** One color per UNCOLORED theme (input order), each pick counted before
 * the next — the "Assign colors" batch. Colored themes are untouched. */
export function assignColors(
  themes: ReadonlyArray<{ slug: string; color: string | null }>,
): Array<{ slug: string; color: string }> {
  const counts = usage(themes.map((theme) => theme.color));
  const out: Array<{ slug: string; color: string }> = [];
  for (const theme of themes) {
    if (theme.color) continue;
    const color = leastUsed(counts);
    counts.set(color, counts.get(color)! + 1);
    out.push({ slug: theme.slug, color });
  }
  return out;
}
