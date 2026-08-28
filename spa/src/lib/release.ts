// Release display/parse helpers (TCK-0054): the stored wire value is a
// bare number (`release: 3`, types.ts), but every human surface reads
// "R3" (the CLI's `--release 3` shorthand and the roadmap idiom). The
// text inputs take "3" or "R3" alike — display and parse only, never a
// wire-format change. No fetches, no state — unit-tested directly;
// Detail's sidebar and the composer share these.

/** `3` → `R3`; null (no release) renders as the empty string so inputs
 * fall back to their placeholder. */
export function formatRelease(release: number | null): string {
  return release === null ? "" : `R${release}`;
}

/** The text input's value → a release number: trim, accept a bare or
 * R-prefixed integer (`3`, `R3`, `r3`), everything else (empty, junk,
 * a bare `R`) is undefined = "leave unchanged". */
export function parseRelease(text: string): number | undefined {
  const trimmed = text.trim();
  const match = /^r?(\d+)$/i.exec(trimmed);
  return match === null ? undefined : Number(match[1]);
}
