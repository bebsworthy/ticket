// Envelope unwrap + error surfaces (spec "API client"): ApiError for
// `ok:false` / network / non-envelope shapes, ConflictError for the CLI's
// exit-2 channel (HTTP 409 with `ok:true`) carrying the byte-pinned
// resolve commands from `data.conflicts[].commands` VERBATIM (TCK-0020
// ruling — the shapes below mirror crates/ticket/tests/api.rs's seeded
// 409, including the byte-pinned two-space `--keep-db` quirk that proves
// "never re-formatted").

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { ApiError, ConflictError, projectApiPath, request, withQuery } from "../src/api/envelope.ts";
import { envelopeError, jsonResponse, navigate, ok } from "./helpers.ts";

let fetchMock: ReturnType<typeof vi.fn>;

beforeEach(() => {
  navigate("/TCK"); // a project route: project paths gain /api/projects/TCK
  fetchMock = vi.fn();
  vi.stubGlobal("fetch", fetchMock);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("request: envelope unwrapping", () => {
  it("unwraps ok:true data", async () => {
    fetchMock.mockResolvedValue(ok({ answer: 42 }));
    const data = await request<{ answer: number }>("GET", "/api/health");
    expect(data).toEqual({ answer: 42 });
  });

  it("sends method, body, and JSON content-type", async () => {
    fetchMock.mockResolvedValue(ok({}));
    await request("POST", "/api/tasks", { title: "x" });
    const init = fetchMock.mock.calls[0]?.[1] as RequestInit;
    expect(init.method).toBe("POST");
    expect(init.headers).toMatchObject({ "Content-Type": "application/json" });
    expect(init.body).toBe(JSON.stringify({ title: "x" }));
  });

  it("a STRING body is already wire JSON — sent verbatim (taskUpdate's stdin shape)", async () => {
    fetchMock.mockResolvedValue(ok({}));
    const patch = JSON.stringify({ status: "doing" });
    await request("PATCH", "/api/tasks/TCK-0001", patch);
    const init = fetchMock.mock.calls[0]?.[1] as RequestInit;
    // NOT double-encoded: the server parses the body as the merge-patch
    // object itself (crates/ticket tests/api.rs pins this shape).
    expect(init.body).toBe(patch);
    expect(init.headers).toMatchObject({ "Content-Type": "application/json" });
  });

  it("rewrites project paths to /api/projects/<CODE>/… from the active route (synchronously — the cold-load race fix)", async () => {
    navigate("/ALP/t/ALP-0001");
    fetchMock.mockImplementation(() => Promise.resolve(ok({})));
    await request("GET", "/api/tasks?status=open");
    expect(fetchMock.mock.calls[0]?.[0]).toBe("/api/projects/ALP/tasks?status=open");
    await request("PATCH", "/api/tasks/ALP-0001", "{}");
    expect(fetchMock.mock.calls[1]?.[0]).toBe("/api/projects/ALP/tasks/ALP-0001");
  });

  it("leaves the global routes alone", async () => {
    fetchMock.mockImplementation(() => Promise.resolve(ok({})));
    await request("GET", "/api/projects");
    await request("GET", "/api/health");
    expect(fetchMock.mock.calls.map((call) => call[0])).toEqual(["/api/projects", "/api/health"]);
    expect(projectApiPath("/api/projects/KITE/tasks")).toBe("/api/projects/KITE/tasks");
  });

  it("refuses a project-scoped call with no active project instead of sending it projectless", async () => {
    navigate("/");
    await expect(request("GET", "/api/tasks")).rejects.toThrow(/outside a project route/);
    expect(fetchMock).not.toHaveBeenCalled();
    // Global routes still work on root (the picker).
    fetchMock.mockResolvedValue(ok([]));
    await request("GET", "/api/projects");
    expect(fetchMock.mock.calls[0]?.[0]).toBe("/api/projects");
  });

  it("an explicit code wins over the route; it is URL-encoded", () => {
    expect(projectApiPath("/api/events", "KITE")).toBe("/api/projects/KITE/events");
    expect(projectApiPath("/api/streams", "A B")).toBe("/api/projects/A%20B/streams");
  });

  it("no request sets a project header (the header is gone, TCK-nmah)", async () => {
    fetchMock.mockResolvedValue(ok({}));
    await request("POST", "/api/tasks", { title: "x" });
    const headers = (fetchMock.mock.calls[0]?.[1] as RequestInit).headers as Record<string, string>;
    expect(Object.keys(headers).map((name) => name.toLowerCase())).not.toContain("x-ticket-project");
    // Grep-level: no SPA source spells the old header (vitest runs in
    // spa/; import.meta.url is not a file URL under jsdom).
    const files: string[] = [];
    const walk = (dir: string) => {
      for (const entry of readdirSync(dir)) {
        const full = join(dir, entry);
        if (statSync(full).isDirectory()) walk(full);
        else if (/\.(ts|svelte)$/.test(full)) files.push(full);
      }
    };
    walk(resolve(process.cwd(), "src"));
    expect(files.length).toBeGreaterThan(25);
    for (const file of files) {
      expect(readFileSync(file, "utf8").toLowerCase(), file).not.toContain("x-ticket-project");
    }
  });

  it("throws ApiError {status, code, message, details} on ok:false", async () => {
    fetchMock.mockResolvedValue(
      envelopeError(404, "not-found", "no such task", { id: "TCK-9999" }),
    );
    const error = await request("GET", "/api/tasks/TCK-9999").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ApiError);
    const api = error as ApiError;
    expect(api.status).toBe(404);
    expect(api.code).toBe("not-found");
    expect(api.message).toBe("no such task");
    expect(api.details).toEqual({ id: "TCK-9999" });
  });

  it("throws a network ApiError when fetch itself fails", async () => {
    fetchMock.mockRejectedValue(new TypeError("fetch failed"));
    const error = await request("GET", "/api/health").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect((error as ApiError).status).toBe(0);
    expect((error as ApiError).code).toBe("network");
  });

  it("throws a typed ApiError for a non-envelope response", async () => {
    fetchMock.mockResolvedValue(new Response("gateway said no", { status: 502 }));
    const error = await request("GET", "/api/health").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect((error as ApiError).code).toBe("http-502");
    expect((error as ApiError).message).toContain("unexpected response (502)");
  });
});

describe("request: the needs-attention 409 (ok:true)", () => {
  // The seeded shape from crates/ticket/tests/api.rs — a GET /api/sync on a
  // hand-edited mirror file: 409, ok:true, data.conflicts[0].commands with
  // the byte-pinned strings (note the TWO spaces before the spec in
  // keep_db — verbatim means verbatim).
  const seeded409 = {
    tickets: [
      { id: "TCK-0001", state: "conflict", files: [{ path: "/tmp/x/docs/tasks/TCK-0001-Sync_purity/spec.md", state: "conflict" }] },
    ],
    imports: [],
    adoptions: [],
    conflicts: [
      {
        path: "/tmp/x/docs/tasks/TCK-0001-Sync_purity/spec.md",
        file_hash: "9b2f",
        db_rev: "5a1c",
        reason: "both sides changed since the last sync point",
        commands: {
          keep_file: "ticket sync --keep-file /tmp/x/docs/tasks/TCK-0001-Sync_purity/spec.md",
          keep_db: "ticket sync --keep-db  TCK-0001:spec.md",
        },
      },
    ],
    extra: [],
    counts: { conflicts: 1, missing: 0, extra: 0, clean: 0 },
    stray_temp_files: [],
  };

  it("throws ConflictError carrying the records and the VERBATIM commands", async () => {
    fetchMock.mockResolvedValue(jsonResponse({ ok: true, data: seeded409 }, 409));
    const error = await request("GET", "/api/sync").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ConflictError);
    const conflict = error as ConflictError;
    expect(conflict).toBeInstanceOf(ApiError);
    expect(conflict.status).toBe(409);
    expect(conflict.conflicts).toHaveLength(1);
    expect(conflict.conflicts[0]?.reason).toContain("both sides changed");
    // Verbatim, in listing order (keep_file before keep_db), two-space
    // quirk intact — the UI must never re-quote or re-space these.
    expect(conflict.commands).toEqual([
      "ticket sync --keep-file /tmp/x/docs/tasks/TCK-0001-Sync_purity/spec.md",
      "ticket sync --keep-db  TCK-0001:spec.md",
    ]);
  });

  it("flattens commands across multiple conflict records", async () => {
    const data = {
      ...seeded409,
      conflicts: [
        seeded409.conflicts[0] as Record<string, unknown>,
        {
          path: "/tmp/x/docs/tasks/TCK-0002-Beta/desc.md",
          file_hash: "aa",
          db_rev: "bb",
          reason: "missing from db",
          commands: {
            keep_file: "ticket sync --keep-file /tmp/x/docs/tasks/TCK-0002-Beta/desc.md",
            keep_db: "ticket sync --keep-db  TCK-0002:desc.md",
          },
        },
      ],
    };
    fetchMock.mockResolvedValue(jsonResponse({ ok: true, data }, 409));
    const conflict = (await request("GET", "/api/sync").catch((e: unknown) => e)) as ConflictError;
    expect(conflict.commands).toHaveLength(4);
    expect(conflict.commands[3]).toBe("ticket sync --keep-db  TCK-0002:desc.md");
  });

  it("handles a warnings-only 409 (no conflict records)", async () => {
    fetchMock.mockResolvedValue(
      jsonResponse(
        { ok: true, data: { ...seeded409, conflicts: [], warnings: ["mirror drift: 1 file"] } },
        409,
      ),
    );
    const conflict = (await request("POST", "/api/sync", {}).catch((e: unknown) => e)) as ConflictError;
    expect(conflict.conflicts).toEqual([]);
    expect(conflict.commands).toEqual([]);
    expect(conflict.message).toContain("mirror drift: 1 file");
  });

  it("a 200 ok:true is NOT a conflict", async () => {
    fetchMock.mockResolvedValue(ok({ counts: { conflicts: 0 } }));
    const data = await request("GET", "/api/sync");
    expect(data).toEqual({ counts: { conflicts: 0 } });
  });
});

describe("withQuery", () => {
  it("skips undefined values", () => {
    expect(withQuery("/api/tasks", { q: undefined, theme: undefined })).toBe("/api/tasks");
  });

  it("stringifies numbers and repeats array params", () => {
    const path = withQuery("/api/tasks", { status: ["todo", "doing"], limit: 0 });
    expect(path).toBe("/api/tasks?status=todo&status=doing&limit=0");
  });

  it("encodes values", () => {
    expect(withQuery("/api/search", { q: "hello world&more" })).toBe(
      "/api/search?q=hello+world%26more",
    );
  });
});
