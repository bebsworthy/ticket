// The palette command registry (TCK-0055) over jsdom: the re-homed five
// navigation commands keep their ids/labels/run behavior, the new actor
// rows (project switch, dark mode, copy link, board filter/sort/clear)
// derive from the shared query cache, board-scope rows list only on the
// board route, and the component's substring filter behaves exactly as
// before — one list, narrowed by label substring.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import CommandPalette from "../src/components/CommandPalette.svelte";
import { drainBoardCommands, boardCommands } from "../src/lib/boardCommands.svelte.ts";
import { help } from "../src/lib/help.svelte.ts";
import { consumeNewTicketRequest } from "../src/lib/newTicket.svelte.ts";
import { buildPaletteCommands } from "../src/lib/paletteCommands.svelte.ts";
import { palette } from "../src/lib/palette.svelte.ts";
import { setThemeMode, theme } from "../src/lib/theme.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";
import { projectKey, resetQueries, useQuery } from "../src/state/queries.svelte.ts";
import { detailCommands } from "../src/lib/detailCommands.svelte.ts";
import { mountInto, navigate, ok, apiUrl } from "./helpers.ts";

// --- the mocked world ---------------------------------------------------------------

const PROJECTS = [
  { shortcode: "TCK", path: "/tmp/hermetic-x", task_dir: "/tmp/hermetic-x/docs/tasks", registered_at: "2026-08-24T18:00:00Z", tickets: 2, open_tickets: 2 },
  { shortcode: "ALP", path: "/tmp/alpine", task_dir: "/tmp/alpine/docs/tasks", registered_at: "2026-08-24T18:00:00Z", tickets: null, open_tickets: null },
];

const THEMES = [
  { slug: "web-ui", name: "Web UI", description: null, color: "#0969da", tickets: 1 },
  { slug: "storage", name: "Storage", description: "db + mirrors", color: null, tickets: 1 },
];

const DOCS = {
  available: true,
  task_dir: "docs/tasks",
  files: [
    { path: "docs/adr/0002-x.md", title: "Embedding model", size: 1, stamp: "1", excluded: false },
    { path: "docs/embed.md", title: null, size: 1, stamp: "1", excluded: false },
    { path: "embed/README.md", title: "Read me", size: 1, stamp: "1", excluded: false },
    { path: "seeds/embed.md", title: "Embed seed", size: 1, stamp: "1", excluded: true },
  ],
};

const template = (name: string, title: string, problem?: string) => ({
  name,
  title,
  status: null,
  theme: null,
  release: null,
  description: "",
  spec: null,
  ...(problem === undefined ? {} : { problem }),
});
let templates: ReturnType<typeof template>[] = [];

function apiFetch(input: RequestInfo | URL): Promise<Response> {
  const path = apiUrl(input).pathname;
  if (path === "/api/projects") return Promise.resolve(ok(PROJECTS));
  if (path === "/api/themes") return Promise.resolve(ok(THEMES));
  if (path === "/api/templates") return Promise.resolve(ok(templates));
  if (path === "/api/search") return Promise.resolve(ok([]));
  if (path === "/api/docs") return Promise.resolve(ok(DOCS));
  return Promise.resolve(ok({ unexpected: path }));
}

// --- harness -------------------------------------------------------------------------

let cleanup: (() => void) | null = null;

/** Mount the palette (code TCK) and pop it open — the shell's ⌘K stand-in. */
function openPalette(): HTMLElement {
  const harness = mountInto(CommandPalette, { code: "TCK" });
  cleanup = harness.destroy;
  palette.open = true;
  flushSync();
  return harness.target;
}

function commandLabels(target: HTMLElement): string[] {
  return [...target.querySelectorAll('[data-testid="palette-command"] .label')].map(
    (el) => el.textContent ?? "",
  );
}

/** Type into the palette input (Svelte's oninput needs the input event). */
function type(target: HTMLElement, text: string): void {
  const input = target.querySelector('[data-testid="palette-input"]') as HTMLInputElement;
  input.value = text;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

async function until(predicate: () => void): Promise<void> {
  await vi.waitFor(
    () => {
      flushSync();
      predicate();
    },
    { timeout: 2000 },
  );
}

beforeEach(() => {
  templates = [];
  resetQueries();
  localStorage.clear();
  boardCommands.pending = [];
  boardCommands.selectedId = null;
  navigate("/TCK");
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  palette.open = false;
  help.open = false; // cmd-help flips this module flag; keep tests orderable
  vi.unstubAllGlobals();
});

// --- the registry (pure) --------------------------------------------------------------

describe("palette command registry (TCK-0055)", () => {
  it("globals survive the re-homing: the five legacy commands keep id, label, and scope", () => {
    navigate("/TCK/themes");
    const commands = buildPaletteCommands("TCK", {});
    const byId = new Map(commands.map((command) => [command.id, command]));
    for (const id of ["cmd-board", "cmd-themes", "cmd-questions", "cmd-new", "cmd-help", "cmd-dark-mode"]) {
      const command = byId.get(id);
      expect(command, id).toBeTruthy();
      expect(command!.scope).toBe("global");
    }
    expect(byId.get("cmd-new")?.label).toBe("New ticket");
    expect(byId.get("cmd-new")?.hint).toBe("opens on the board");
    expect(byId.get("cmd-help")?.label).toBe("Keyboard shortcuts");
    expect(byId.get("cmd-themes")?.label).toBe("Go to themes");
  });

  it("the re-homed nav commands navigate exactly as before", () => {
    navigate("/TCK/themes");
    const byId = new Map(buildPaletteCommands("TCK", {}).map((c) => [c.id, c]));
    byId.get("cmd-board")!.run();
    expect(location.pathname).toBe("/TCK/board");
    for (const view of ["list", "timeline", "streams"]) {
      byId.get(`cmd-${view}`)!.run();
      expect(location.pathname).toBe(`/TCK/${view}`);
    }
    byId.get("cmd-questions")!.run();
    expect(location.pathname).toBe("/TCK/q");
    expect(router.route).toEqual({ name: "questions", code: "TCK" });
  });

  it("switch project rows: one per registry project, the switcher's navigation", () => {
    navigate("/TCK/timeline?theme=web-ui");
    const commands = buildPaletteCommands("TCK", { projects: PROJECTS });
    const alp = commands.find((command) => command.id === "cmd-project-ALP");
    expect(alp?.label).toBe("Switch project → ALP");
    expect(alp?.scope).toBe("global");
    alp!.run();
    // TCK-jg75: the page stays, the filters do not.
    expect(location.pathname + location.search).toBe("/ALP/timeline");
  });

  it("scope gating: board rows list only on the board route, copy link only on detail", () => {
    navigate("/TCK/themes");
    let labels = buildPaletteCommands("TCK", { themes: THEMES }).map((c) => c.label);
    expect(labels.join("|")).not.toContain("Clear filters");
    expect(labels.join("|")).not.toContain("Theme filter:");

    navigate("/TCK");
    labels = buildPaletteCommands("TCK", { themes: THEMES }).map((c) => c.label);
    expect(labels).toContain("Clear filters");
    expect(labels).not.toContain("Sort priority"); // removed with the sort feature (TCK-0080)
    expect(labels).not.toContain("Copy link to this ticket");

    // TCK-jg75: the filters act on every view that has them.
    navigate("/TCK/timeline");
    labels = buildPaletteCommands("TCK", { themes: THEMES }).map((c) => c.label);
    expect(labels).toContain("Clear filters");
    navigate("/TCK/streams");
    labels = buildPaletteCommands("TCK", { themes: THEMES }).map((c) => c.label);
    expect(labels).not.toContain("Clear filters");

    navigate("/TCK/t/TCK-0001");
    labels = buildPaletteCommands("TCK", { themes: THEMES }).map((c) => c.label);
    expect(labels).toContain("Copy link to this ticket");
    expect(labels.join("|")).not.toContain("Clear filters");
  });

  it("TCK-c04z: a deleted ticket's page drops the parent/child verbs for Restore", async () => {
    navigate("/TCK/t/TCK-0001");
    const show = (deleted: boolean) => ({
      ticket: { id: "TCK-0001" },
      parent: { id: "TCK-0009", title: "P", status: "doing" },
      deleted,
    });
    const entry = useQuery(projectKey("TCK", "/api/tasks/TCK-0001"), async () => show(true));
    await until(() => expect(entry.data).toBeDefined());
    let ids = buildPaletteCommands("TCK", {}).map((c) => c.id);
    expect(ids).toContain("cmd-restore");
    expect(ids).not.toContain("cmd-set-parent");
    expect(ids).not.toContain("cmd-new-child");
    expect(ids).toContain("cmd-open-parent"); // navigation stays
    const restore = buildPaletteCommands("TCK", {}).find((c) => c.id === "cmd-restore")!;
    expect(restore.label).toBe("Restore this ticket");
    expect(restore.scope).toBe("detail");
    restore.run();
    expect(detailCommands.restoreFor).toBe("TCK-0001"); // the mounted Detail consumes it
    detailCommands.restoreFor = null;

    entry.data = show(false) as typeof entry.data;
    ids = buildPaletteCommands("TCK", {}).map((c) => c.id);
    expect(ids).not.toContain("cmd-restore");
    expect(ids).toEqual(expect.arrayContaining(["cmd-set-parent", "cmd-new-child"]));
  });

  it("theme rows set the shared theme filter", () => {
    navigate("/TCK");
    const commands = buildPaletteCommands("TCK", { themes: THEMES });
    const ui = commands.find((command) => command.id === "cmd-filter-theme-web-ui");
    expect(ui?.label).toBe("Theme filter: web-ui");
    expect(ui?.scope).toBe("board");
    expect(location.search).toBe(""); // nothing until run
    ui!.run();
    expect(location.search).toBe("?theme=web-ui");
    expect(commands.some((command) => command.id === "cmd-filter-theme-storage")).toBe(true);
  });

  it("toggle dark mode flips the SHARED theme state (button + palette stay in sync)", () => {
    const before = theme.mode;
    const applied = theme.applied;
    const dark = buildPaletteCommands("TCK", {}).find((command) => command.id === "cmd-dark-mode")!;
    dark.run();
    // TCK-0100: the toggle flips the APPLIED scheme into an explicit mode.
    expect(theme.applied).toBe(applied === "dark" ? "light" : "dark");
    expect(theme.mode).toBe(theme.applied);
    expect(document.documentElement.dataset.theme).toBe(theme.applied);
    setThemeMode(before); // leave the module state as found
  });

  it("TCK-0100: the appearance commands pick system / light / dark explicitly", () => {
    const before = theme.mode;
    const commands = buildPaletteCommands("TCK", {});
    commands.find((command) => command.id === "cmd-theme-dark")!.run();
    expect(theme.mode).toBe("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");
    commands.find((command) => command.id === "cmd-theme-light")!.run();
    expect(document.documentElement.dataset.theme).toBe("light");
    // jsdom has no matchMedia: "system" resolves to light there.
    commands.find((command) => command.id === "cmd-theme-system")!.run();
    expect(theme.mode).toBe("system");
    expect(theme.applied).toBe("light");
    // The current mode is hinted on its row.
    const rebuilt = buildPaletteCommands("TCK", {});
    expect(rebuilt.find((command) => command.id === "cmd-theme-system")?.hint).toBe("current");
    expect(rebuilt.find((command) => command.id === "cmd-theme-dark")?.hint).toBeUndefined();
    setThemeMode(before);
  });
});

// --- the palette component over the registry ------------------------------------------

describe("CommandPalette: the project's documents (TCK-k59a)", () => {
  const docRows = (target: HTMLElement): string[] =>
    [...target.querySelectorAll('[data-testid="palette-doc"]')].map((el) => el.textContent?.replace(/\s+/g, " ").trim() ?? "");
  const asked = (): number =>
    vi.mocked(fetch).mock.calls.filter(([input]) => apiUrl(input as string).pathname === "/api/docs").length;

  it("matches titles and paths, only with a query; the excluded are not listed", async () => {
    const target = openPalette();
    await until(() => expect(commandLabels(target).length).toBeGreaterThan(5));
    expect(docRows(target)).toEqual([]);
    expect(asked()).toBe(0);
    type(target, "embed");
    await until(() => expect(docRows(target)).toHaveLength(3));
    expect(docRows(target)).toEqual([
      "Embedding model docs/adr/0002-x.md",
      "embed.md docs/embed.md",
      "Read me embed/README.md",
    ]);
    expect(target.querySelector('[data-section="docs"]')?.getAttribute("aria-label")).toBe("Documents");
    type(target, "embedding");
    expect(docRows(target)).toHaveLength(1);
    expect(asked()).toBe(1);
    target.querySelector<HTMLElement>('[data-testid="palette-doc"]')!.click();
    expect(router.route).toEqual({ name: "docs", code: "TCK", path: "docs/adr/0002-x.md" });
    expect(palette.open).toBe(false);
  });

  it("“Go to docs” is a command", () => {
    buildPaletteCommands("TCK", {}).find((command) => command.id === "cmd-docs")!.run();
    expect(location.pathname).toBe("/TCK/docs");
  });
});

it("“Go to activity” is a command (TCK-9trw)", () => {
  buildPaletteCommands("TCK", {}).find((command) => command.id === "cmd-activity")!.run();
  expect(location.pathname).toBe("/TCK/activity");
});

describe("ticket templates (TCK-e97g)", () => {
  it("each usable one is a command that opens the composer with it", () => {
    const rows = [template("spike", "Spike"), template("bug", "Bug report"), template("odd", "Odd", "broken")];
    const commands = buildPaletteCommands("TCK", { templates: rows });
    expect(commands.filter((c) => c.label.startsWith("New ")).map((c) => c.label)).toEqual([
      "New ticket",
      "New Bug report",
      "New Spike",
      "New document",
    ]);
    commands.find((c) => c.id === "cmd-new-template-bug")!.run();
    expect(consumeNewTicketRequest()).toEqual({ parent: null, template: "bug" });
    expect(buildPaletteCommands(null, { templates: rows }).some((c) => c.label.startsWith("New "))).toBe(false);
  });

  it("the palette asks for them each time it opens", async () => {
    templates = [template("bug", "Bug report")];
    const target = openPalette();
    await until(() => expect(commandLabels(target)).toContain("New Bug report"));
    templates = [template("bug", "Defect")];
    palette.open = false;
    flushSync();
    palette.open = true;
    flushSync();
    await until(() => expect(commandLabels(target)).toContain("New Defect"));
    expect(commandLabels(target)).not.toContain("New Bug report");
  });
});

describe("CommandPalette over the registry (jsdom)", () => {
  it("the substring filter is unchanged: typing narrows by label substring", async () => {
    const target = openPalette();
    await until(() => expect(commandLabels(target).length).toBeGreaterThan(5));
    type(target, "themes");
    expect(commandLabels(target)).toEqual(["Go to themes"]);
    type(target, "go");
    expect(commandLabels(target)).toEqual([
      "Go to board",
      "Go to list",
      "Go to timeline",
      "Go to streams",
      "Go to docs",
      "Go to activity",
      "Go to themes",
      "Go to questions",
    ]);
    type(target, "zzz");
    expect(commandLabels(target)).toEqual([]);
    expect(target.querySelector('[data-testid="palette-empty"]')).toBeTruthy();
  });

  it("board rows are mount-gated: absent on /TCK/themes, present on /TCK", async () => {
    navigate("/TCK/themes");
    const themesTarget = openPalette();
    await until(() => expect(commandLabels(themesTarget)).toContain("Go to themes"));
    await until(() => expect(commandLabels(themesTarget)).toContain("Switch project → ALP"));
    expect(commandLabels(themesTarget).join("|")).not.toContain("Clear filters");
    expect(commandLabels(themesTarget).join("|")).not.toContain("Theme filter:");

    cleanup?.();
    cleanup = null;
    palette.open = false;
    navigate("/TCK");
    const boardTarget = openPalette();
    await until(() => expect(commandLabels(boardTarget)).toContain("Theme filter: web-ui"));
    const labels = commandLabels(boardTarget);
    expect(labels).toContain("Clear filters");
    expect(labels).toEqual(
      expect.arrayContaining(["Theme filter: web-ui", "Theme filter: storage"]),
    );
  });

  it("the detail scope mounts the copy-link row on a ticket page only", async () => {
    navigate("/TCK/t/TCK-0001");
    const target = openPalette();
    await until(() => expect(commandLabels(target)).toContain("Copy link to this ticket"));
    expect(commandLabels(target).join("|")).not.toContain("Clear filters");
  });
});
