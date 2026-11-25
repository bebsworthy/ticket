// The palette command registry (TCK-0055): the ⌘K surface stops being
// navigation-only and becomes an actor. Commands are DATA — id, label,
// scope, and a run() that either navigates (router.go) or acts through
// an existing channel (newTicketIn / views / requestBoardCommand /
// toggleTheme / the clipboard) — so the palette keeps one list, one
// substring filter, and one execution path no matter who contributes.
//
// Scope gating reads the router singleton at build time: "global" rows
// list wherever a project is active, "board" rows only where they
// act (the filters on board/list/timeline, the cursor verbs on board/list), "detail" rows
// only on a ticket page. The dynamic rows derive from the cache contents
// the component passes in — the SAME query entries Board and the
// switcher mount (/api/projects registry-wide, /api/themes per project)
// — so no extra fetches, and no dead commands: a theme that does not
// exist never lists.

import type { ProjectRow, TaskShowData, Template, ThemeRow } from "../api/types.ts";
import { peekQuery, projectKey } from "../state/queries.svelte.ts";
import { boardCommands, requestBoardCommand } from "./boardCommands.svelte.ts";
import { requestParentPicker } from "./relationsCommands.svelte.ts";
import { copyText } from "./clipboard.ts";
import { requestRestore } from "./detailCommands.svelte.ts";
import { newDocHref } from "./docLinks.ts";
import { help } from "./help.svelte.ts";
import { router } from "./router.svelte.ts";
import { isLaneView } from "./lastView.ts";
import { newTicketIn, projectPath, views } from "./ticketViews.svelte.ts";
import { usableTemplates } from "./templates.ts";
import { setThemeMode, theme, toggleTheme } from "./theme.svelte.ts";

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
  templates?: Template[];
}

/** The rows visible at the CURRENT route for `projectCode` (null on the
 * cross-project inbox: no project to act in, TCK-st5d). `projects` /
 * `themes` are the (possibly still-empty) cache contents: dynamic rows
 * simply appear when the data lands. */
export function buildPaletteCommands(
  projectCode: string | null,
  data: PaletteCommandData,
): PaletteCommand[] {
  // Defensive over the cache: an entry mid-fetch (or a mocked server that
  // answered a non-array) must not crash the palette.
  const projects: ProjectRow[] = Array.isArray(data.projects) ? data.projects : [];
  const themes: ThemeRow[] = Array.isArray(data.themes) ? data.themes : [];
  const templates = usableTemplates(data.templates);
  const detail = router.route.name === "detail" ? router.route : null;

  const inProject: PaletteCommand[] = projectCode === null ? [] : [
    {
      id: "cmd-board",
      label: "Go to board",
      scope: "global",
      run: () => router.go(views.href("board", projectCode)),
    },
    {
      id: "cmd-list",
      label: "Go to list",
      scope: "global",
      run: () => router.go(views.href("list", projectCode)),
    },
    {
      id: "cmd-timeline",
      label: "Go to timeline",
      scope: "global",
      run: () => router.go(views.href("timeline", projectCode)),
    },
    {
      id: "cmd-streams",
      label: "Go to streams",
      scope: "global",
      run: () => router.go(views.href("streams", projectCode)),
    },
    {
      id: "cmd-docs",
      label: "Go to docs",
      scope: "global",
      run: () => router.go(`/${projectCode}/docs`),
    },
    {
      id: "cmd-activity",
      label: "Go to activity",
      scope: "global",
      run: () => router.go(`/${projectCode}/activity`),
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
      run: () => newTicketIn(projectCode),
    },
    ...templates.map(({ name, title }): PaletteCommand => ({
      id: `cmd-new-template-${name}`,
      label: `New ${title}`,
      hint: "opens on the board",
      scope: "global",
      run: () => newTicketIn(projectCode, { template: name }),
    })),
    {
      id: "cmd-new-doc",
      label: "New document",
      scope: "global",
      run: () => router.go(newDocHref(projectCode, "")),
    },
    {
      id: "cmd-all-questions",
      label: "All questions",
      hint: "every project",
      scope: "global",
      run: () => router.go("/q"),
    },
  ];
  const commands: PaletteCommand[] = [
    ...inProject,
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
      label: `Switch project → ${project.shortcode}`,
      scope: "global",
      run: () => router.go(projectPath(project.shortcode)),
    });
  }

  if (detail) {
    const { code, id } = detail;
    commands.push({
      id: "cmd-copy-link",
      label: "Copy link to this ticket",
      scope: "detail",
      // The card menu's copy recipe minus its toast: the palette closes on
      // execute, and clipboard failure here degrades to a silent no-op.
      run: () => {
        const url = `${location.origin}/${code}/t/${encodeURIComponent(id)}`;
        void copyText(url).catch(() => undefined);
      },
    });
    // TCK-0116: the parent verbs on this ticket (Open parent only when
    // the mounted detail's payload names one). TCK-c04z: a deleted
    // ticket is read-only — no parent/child writes, a Restore instead
    // (the mounted Detail runs it, banner and all).
    const shown = peekQuery<TaskShowData>(projectKey(code, `/api/tasks/${id}`));
    if (shown?.deleted) {
      commands.push({
        id: "cmd-restore",
        label: "Restore this ticket",
        hint: id,
        scope: "detail",
        run: () => requestRestore(id),
      });
    } else {
      commands.push(
        {
          id: "cmd-set-parent",
          label: shown?.parent ? "Change parent…" : "Set parent…",
          hint: id,
          scope: "detail",
          run: () => requestParentPicker(id),
        },
        {
          id: "cmd-new-child",
          label: "New child",
          hint: `of ${id}`,
          scope: "detail",
          run: () => newTicketIn(code, { parent: id }),
        },
      );
    }
    if (shown?.parent) {
      const parentId = shown.parent.id;
      commands.push({
        id: "cmd-open-parent",
        label: "Open parent",
        hint: parentId,
        scope: "detail",
        run: () => router.go(`/${code}/t/${encodeURIComponent(parentId)}`),
      });
    }
  }

  commands.push({
    id: "cmd-dark-mode",
    label: "Toggle dark mode",
    scope: "global",
    run: toggleTheme,
  });
  // TCK-0100: the header's tri-state, explicitly — the toggle above flips
  // the applied scheme; these pick a mode (the current one is hinted).
  for (const [mode, label] of [
    ["system", "Appearance: follow system"],
    ["light", "Appearance: light"],
    ["dark", "Appearance: dark"],
  ] as const) {
    commands.push({
      id: `cmd-theme-${mode}`,
      label,
      hint: theme.mode === mode ? "current" : undefined,
      scope: "global",
      run: () => setThemeMode(mode),
    });
  }

  const view = router.route.name;
  if (isLaneView(view) || view === "timeline") {
    commands.push({
      id: "cmd-clear-filters",
      label: "Clear filters",
      hint: view,
      scope: "board",
      run: () => views.clear(),
    });
    for (const t of themes) {
      commands.push({
        id: `cmd-filter-theme-${t.slug}`,
        label: `Theme filter: ${t.slug}`,
        hint: view,
        scope: "board",
        run: () => views.setShared("theme", t.slug),
      });
    }
  }
  if (isLaneView(view)) {
    // TCK-0116: the parent verbs on the cursor card.
    const cursor = boardCommands.selectedId;
    if (cursor) {
      commands.push(
        {
          id: "cmd-set-parent",
          label: "Set parent…",
          hint: cursor,
          scope: "board",
          run: () => requestBoardCommand({ kind: "set-parent" }),
        },
        {
          id: "cmd-new-child",
          label: "New child",
          hint: `of ${cursor}`,
          scope: "board",
          run: () => requestBoardCommand({ kind: "new-child" }),
        },
      );
      if (boardCommands.selectedParent) {
        commands.push({
          id: "cmd-open-parent",
          label: "Open parent",
          hint: boardCommands.selectedParent,
          scope: "board",
          run: () => requestBoardCommand({ kind: "open-parent" }),
        });
      }
    }
  }

  return commands;
}
