// The palette command registry (TCK-0055): the ⌘K surface stops being
// navigation-only and becomes an actor. Commands are DATA — id, label,
// scope, and a run() that either navigates (router.go) or acts through
// an existing channel (requestNewTicket / requestBoardCommand /
// toggleTheme / the clipboard) — so the palette keeps one list, one
// substring filter, and one execution path no matter who contributes.
//
// Scope gating reads the router singleton at build time: "global" rows
// list wherever a project is active, "board" rows only on the board
// (filter/sort commands would dead-end on other routes), "detail" rows
// only on a ticket page. The dynamic rows derive from the cache contents
// the component passes in — the SAME query entries Board and the
// switcher mount (/api/projects registry-wide, /api/themes per project)
// — so no extra fetches, and no dead commands: a theme that does not
// exist never lists.

import type { ProjectRow, ThemeRow } from "../api/types.ts";
import { requestBoardCommand } from "./boardCommands.svelte.ts";
import { help } from "./help.svelte.ts";
import { requestNewTicket } from "./newTicket.svelte.ts";
import { router } from "./router.svelte.ts";
import { toggleTheme } from "./theme.svelte.ts";

export interface PaletteCommand {
  id: string;
  label: string;
  hint?: string;
  scope: "global" | "board" | "detail";
  run: () => void;
}

export interface PaletteCommandData {
  projects?: ProjectRow[];
  themes?: ThemeRow[];
}

/** The rows visible at the CURRENT route for `projectCode`. `projects` /
 * `themes` are the (possibly still-empty) cache contents: dynamic rows
 * simply appear when the data lands. */
export function buildPaletteCommands(
  projectCode: string,
  data: PaletteCommandData,
): PaletteCommand[] {
  // Defensive over the cache: an entry mid-fetch (or a mocked server that
  // answered a non-array) must not crash the palette.
  const projects: ProjectRow[] = Array.isArray(data.projects) ? data.projects : [];
  const themes: ThemeRow[] = Array.isArray(data.themes) ? data.themes : [];
  const detail = router.route.name === "detail" ? router.route : null;

  const commands: PaletteCommand[] = [
    {
      id: "cmd-board",
      label: "Go to board",
      scope: "global",
      run: () => router.go(`/${projectCode}`),
    },
    {
      id: "cmd-themes",
      label: "Go to themes",
      scope: "global",
      run: () => router.go(`/${projectCode}/themes`),
    },
    {
      id: "cmd-questions",
      label: "Go to questions",
      scope: "global",
      run: () => router.go(`/${projectCode}/q`),
    },
    {
      id: "cmd-new",
      label: "New ticket",
      hint: "opens on the board",
      scope: "global",
      run: () => {
        if (router.route.name !== "board") router.go(`/${projectCode}`);
        requestNewTicket();
      },
    },
    {
      id: "cmd-help",
      label: "Keyboard shortcuts",
      hint: "?",
      scope: "global",
      run: () => {
        help.open = true;
      },
    },
  ];

  // One row per registry project — the switcher's exact navigation.
  for (const project of projects) {
    commands.push({
      id: `cmd-project-${project.shortcode}`,
      label: `switch project → ${project.shortcode}`,
      scope: "global",
      run: () => router.go(`/${project.shortcode}`),
    });
  }

  if (detail) {
    const { code, id } = detail;
    commands.push({
      id: "cmd-copy-link",
      label: "copy link to this ticket",
      scope: "detail",
      // The card menu's copy recipe minus its toast: the palette closes on
      // execute, and clipboard failure here degrades to a silent no-op.
      run: () => {
        const url = `${location.origin}/${code}/t/${encodeURIComponent(id)}`;
        void navigator.clipboard?.writeText(url).catch(() => undefined);
      },
    });
  }

  commands.push({
    id: "cmd-dark-mode",
    label: "toggle dark mode",
    scope: "global",
    run: toggleTheme,
  });

  if (router.route.name === "board") {
    commands.push(
      {
        id: "cmd-clear-filters",
        label: "clear filters",
        hint: "board",
        scope: "board",
        run: () => requestBoardCommand({ kind: "clear-filters" }),
      },
      {
        id: "cmd-sort-priority",
        label: "sort priority",
        hint: "board",
        scope: "board",
        run: () => requestBoardCommand({ kind: "set-sort", sort: "priority" }),
      },
      {
        id: "cmd-sort-created",
        label: "sort created",
        hint: "board",
        scope: "board",
        run: () => requestBoardCommand({ kind: "set-sort", sort: "created" }),
      },
    );
    for (const t of themes) {
      commands.push({
        id: `cmd-filter-theme-${t.slug}`,
        label: `theme filter: ${t.slug}`,
        hint: "board",
        scope: "board",
        run: () => requestBoardCommand({ kind: "set-filter", theme: t.slug }),
      });
    }
  }

  return commands;
}
