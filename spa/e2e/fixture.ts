// The shared Playwright fixture (TCK-thyp): one hermetic world per spec
// describe, a CLI wrapper that speaks placeholder ids (`./ids.ts`), and a
// `ticket serve --port 0` whose bound port is read from its startup line.
//
//   const p = useProject("BRD", (p) => { p.cli(["task", "new", "x"]); });
//   const { cli, r } = p;            // bound eagerly — safe to destructure
//   test("…", async ({ page }) => page.goto(`${p.base}/BRD`)); // base: late
//
// HERMETIC: every child the fixture spawns gets `hermeticEnv` — the
// runner's env minus EVERY `TICKET_*` key (a dev-env shell exports
// TICKET_REGISTRY / TICKET_EMBED_MODELS_DIR; TICKET_PROJECT / _WORKTREE /
// _ACTOR would steer resolution or authorship) plus HOME, registry and
// models dir inside the world. The runner itself keeps its own env so
// Playwright still finds its browser cache.

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test, type Page } from "@playwright/test";
import { Ids, isDiscussionAdd, isTaskNew } from "./ids.ts";

const here = dirname(fileURLToPath(import.meta.url)); // spa/e2e
export const REPO_ROOT = resolve(here, "..", "..");
const DIST = join(REPO_ROOT, "crates", "ticket", "spa", "dist");

/** The binary under test: `$TICKET_E2E_BIN` (the release leg, TCK-dfx0)
 * or the debug build. */
export const BIN: string = process.env.TICKET_E2E_BIN ?? join(REPO_ROOT, "target", "debug", "ticket");

/** The dist the server reads from disk — `null` when the binary serves
 * its EMBEDDED copy (`$TICKET_E2E_EMBEDDED=1`, TCK-dfx0). */
export const SPA_DIR: string | null = process.env.TICKET_E2E_EMBEDDED === "1" ? null : DIST;

/** The env for a binary child living in `world`: the runner's env with
 * every `TICKET_*` key removed, agent detection off, HOME / registry / models under `world`,
 * the disk SPA when there is one, and git isolated from the user's
 * config (the mirror shells out to git inside a repo). `extra` wins. */
export function hermeticEnv(world: string, extra: Record<string, string> = {}): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (!key.startsWith("TICKET_")) env[key] = value;
  }
  env.HOME = join(world, "home");
  env.TICKET_REGISTRY = join(world, "registry");
  env.TICKET_EMBED_MODELS_DIR = join(world, "models");
  if (SPA_DIR) env.TICKET_SPA_DIR = SPA_DIR;
  env.TICKET_AGENT = ""; // set but empty: no agent detection (TCK-rcvp)
  env.GIT_CONFIG_GLOBAL = "/dev/null";
  env.GIT_CONFIG_NOSYSTEM = "1";
  env.GIT_AUTHOR_NAME = "ticket e2e";
  env.GIT_AUTHOR_EMAIL = "e2e@ticket.invalid";
  env.GIT_COMMITTER_NAME = "ticket e2e";
  env.GIT_COMMITTER_EMAIL = "e2e@ticket.invalid";
  return { ...env, ...extra };
}

export interface CliOptions {
  /** stdin (placeholders rewritten by `cli`, verbatim for `cliRaw`). */
  input?: string;
  /** Prepend `--json`. */
  json?: boolean;
  /** Run in another directory of the world (default: the project). */
  cwd?: string;
  /** Extra env for this one call (e.g. `TICKET_ACTOR`). */
  env?: Record<string, string>;
}

export interface Project {
  /** `http://127.0.0.1:<port>` — set once `beforeAll` has served. */
  readonly base: string;
  readonly code: string;
  /** The world root (temp dir): `home/`, `registry`, `models/`, `proj/`. */
  readonly world: string;
  /** The project directory (`<world>/proj`). */
  readonly dir: string;
  readonly ids: Ids;
  /** Placeholder → real id rewrite (`ids.real`). */
  r(text: string): string;
  /** Run the CLI with placeholders rewritten; learns new ticket ids and
   * comment/question ids from the output. Throws on a non-zero exit. */
  cli(args: string[], options?: CliOptions): string;
  /** Run the CLI verbatim (no rewriting, no learning). */
  cliRaw(args: string[], options?: CliOptions): string;
  /** SIGTERM the server, then respawn it on the SAME port. */
  restart(): Promise<void>;
}

export interface UseProjectOptions {
  /** Spawn `ticket serve` after the seed (default true). */
  serve?: boolean;
  /** The server's working directory (default: the project). Outside it the
   * server has no boot project (`all` in its startup line, TCK-ej25). */
  serveFrom?: (p: Project) => string;
  /** Extra env for the SERVER only (e.g. an empty TICKET_REGISTRY); a
   * function is called with the handle at spawn time (`p.world` is set). */
  env?: Record<string, string> | ((p: Project) => Record<string, string>);
}

/** Register `beforeAll`/`afterAll` in the calling describe: a fresh world,
 * `ticket init <code>`, `seed`, then `ticket serve --port 0`. */
export function useProject(
  code: string,
  seed: (p: Project) => void | Promise<void>,
  opts: UseProjectOptions = {},
): Project {
  const ids = new Ids();
  let world = "";
  let port = 0;
  let server: ChildProcess | undefined;

  const cliRaw = (args: string[], options: CliOptions = {}): string => {
    if (!world) throw new Error("fixture CLI used before beforeAll built the world");
    return execFileSync(BIN, options.json ? ["--json", ...args] : args, {
      cwd: options.cwd ?? join(world, "proj"),
      env: hermeticEnv(world, options.env),
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
      ...(options.input !== undefined ? { input: options.input } : {}),
    });
  };

  const cli = (args: string[], options: CliOptions = {}): string => {
    const input = options.input !== undefined ? { input: ids.real(options.input) } : {};
    const out = cliRaw(ids.args(args), { ...options, ...input });
    if (isTaskNew(args)) ids.learnOutput(out);
    if (isDiscussionAdd(args)) ids.learnDiscussion(out);
    return out;
  };

  const start = async (wanted: number): Promise<void> => {
    const child = spawn(BIN, ["serve", "--port", String(wanted), "--no-open"], {
      cwd: opts.serveFrom?.(project) ?? join(world, "proj"),
      env: hermeticEnv(world, typeof opts.env === "function" ? opts.env(project) : opts.env),
      stdio: ["ignore", "pipe", "pipe"],
    });
    server = child;
    // Drain both pipes: a full buffer would wedge the server.
    child.stdout?.on("data", () => undefined);
    port = await new Promise<number>((resolve_, reject) => {
      let buffered = "";
      const fail = (why: string): void => {
        clearTimeout(timer);
        reject(new Error(`ticket serve for ${code} ${why}; stderr so far:\n${buffered}`));
      };
      const timer = setTimeout(() => fail("printed no startup line in 30 s"), 30_000);
      const onData = (chunk: Buffer): void => {
        buffered += chunk.toString("utf8");
        // `ticket serve · <CODE|all> · http://127.0.0.1:<port>` (server/mod.rs).
        const match = /^ticket serve · \S+ · http:\/\/127\.0\.0\.1:(\d+)\s*$/m.exec(buffered);
        if (!match) return;
        clearTimeout(timer);
        child.off("exit", onExit);
        child.stderr?.off("data", onData);
        child.stderr?.on("data", () => undefined); // keep draining
        resolve_(Number(match[1]));
      };
      const onExit = (status: number | null): void => fail(`exited (${status}) before serving`);
      child.stderr?.on("data", onData);
      child.once("exit", onExit);
    });
    const deadline = Date.now() + 30_000;
    for (;;) {
      try {
        const response = await fetch(`http://127.0.0.1:${port}/api/health`);
        if (response.ok) return;
      } catch {
        // bound but not answering yet
      }
      if (Date.now() > deadline) throw new Error(`ticket serve for ${code} never became healthy`);
      await new Promise((resolve_) => setTimeout(resolve_, 50));
    }
  };

  const stop = async (): Promise<void> => {
    const child = server;
    server = undefined;
    if (!child || child.exitCode !== null || child.signalCode !== null) return;
    await new Promise<void>((resolve_) => {
      const timer = setTimeout(() => {
        child.kill("SIGKILL");
        resolve_();
      }, 2000);
      child.once("exit", () => {
        clearTimeout(timer);
        resolve_();
      });
      child.kill("SIGTERM");
    });
  };

  const project: Project = {
    get base() {
      if (!port) throw new Error(`no server for ${code} (serve: false, or before beforeAll)`);
      return `http://127.0.0.1:${port}`;
    },
    code,
    get world() {
      return world;
    },
    get dir() {
      return join(world, "proj");
    },
    ids,
    r: (text) => ids.real(text),
    cli,
    cliRaw,
    restart: async () => {
      const keep = port;
      await stop();
      await start(keep);
    },
  };

  test.beforeAll(async () => {
    if (!existsSync(BIN)) throw new Error(`e2e needs the binary — run \`cargo build\` first (expected ${BIN})`);
    if (SPA_DIR && !existsSync(join(SPA_DIR, "index.html"))) {
      throw new Error(`e2e needs the built SPA — run \`just spa\` first (expected ${SPA_DIR})`);
    }
    world = mkdtempSync(join(tmpdir(), `ticket-e2e-${code.toLowerCase()}-`));
    mkdirSync(join(world, "home"), { recursive: true });
    mkdirSync(join(world, "proj"), { recursive: true });
    cli(["init", code, "--path", join(world, "proj")]);
    await seed(project);
    if (opts.serve !== false) await start(0);
  });

  test.afterAll(async () => {
    await stop();
    if (world) rmSync(world, { recursive: true, force: true });
  });

  return project;
}

// --- sync points (no fixed waits) -------------------------------------------

/** Two animation frames in the page: scroll events, layout and any
 * frame-deferred handler have run by the time this resolves. Never use it
 * under `page.clock` (rAF is faked there) — use `roundTrip`. */
export async function nextFrames(page: Page): Promise<void> {
  await page.evaluate(
    () => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
  );
}

/** A page-side request round trip: every request a handler issued BEFORE
 * this call has been reported to `page.on("request")` once it resolves. */
export async function roundTrip(page: Page): Promise<void> {
  await page.evaluate(async () => {
    await (await fetch("/api/health")).text();
  });
}

/** The positive sync point behind a "nothing happened" assertion. */
export async function settle(page: Page): Promise<void> {
  await nextFrames(page);
  await roundTrip(page);
}

/** Record every mutating `/api/` request (method other than GET/HEAD) the
 * page issues from now on; the returned getter lists `METHOD path`. Pair
 * it with `settle` before asserting the list is empty. */
export function trackWrites(page: Page): () => string[] {
  const writes: string[] = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (!url.pathname.startsWith("/api/")) return;
    if (request.method() === "GET" || request.method() === "HEAD") return;
    writes.push(`${request.method()} ${url.pathname}`);
  });
  return () => [...writes];
}
