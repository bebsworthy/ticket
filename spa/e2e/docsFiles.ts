// The project both Docs specs serve (TCK-k59a): a git repository with every
// kind of link, ignored files and an excluded folder.

import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { gradientPng } from "./assetFiles.ts";
import { hermeticEnv, type Project } from "./fixture.ts";

const LONG = Array.from({ length: 60 }, (_, i) => `Paragraph ${i} of the long part.`).join("\n\n");

export function write(p: Project, path: string, text: string | Buffer): void {
  const file = join(p.dir, path);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, text);
}

export function seedDocs(p: Project): void {
  execFileSync("git", ["init", "-q"], { cwd: p.dir, env: hermeticEnv(p.world) });
  p.cli(["task", "new", "The linked ticket", "--status", "doing"]); // <CODE>-0001
  const id = p.r(`${p.code}-0001`);
  appendFileSync(join(p.dir, ".ticket/config.toml"), '\n[docs]\nexclude = ["seeds"]\n');
  write(p, ".gitignore", ".ticket/\nsecret.md\nshots/\n");
  write(p, "README.md", "# The project\n\nRead [the guide](docs/guide.md).\n");
  write(p, "secret.md", "# Secret\n");
  write(p, "shots/a b.png", gradientPng(40, 20));
  write(p, "shots/run.log", "ran\n");
  write(p, "seeds/one.md", "# A seed\n");
  write(p, "src/main.rs", "fn main() {}\n");
  write(p, "docs/adr/0001.md", "# ADR 1: The first\n");
  write(
    p,
    "docs/guide.md",
    [
      "---\nname: guide\n---",
      "# The guide",
      "[home](../README.md) [goals](#goals) [old](#old-place) [spec goals](spec%20one.md#goals) [decisions](adr/)",
      `[ticket file](tasks/${id}-The_Linked_Ticket/ticket.md) and ${id} itself`,
      "[source](../src/main.rs:1) [seed](../seeds/one.md) [gone](gone.md) [secret](../secret.md) [log](../shots/run.log:1) [site](https://example.com)",
      "<!-- not shown -->",
      LONG,
      "## Goals",
      "The goals.",
      LONG,
      '<a id="old-place"></a>',
      "The old place.",
      LONG,
      "![shot](../shots/a%20b.png)",
    ].join("\n\n"),
  );
  write(p, "docs/spec one.md", `# Spec one\n\n${LONG}\n\n## Goals\n\nSpec goals.\n\n${LONG}\n`);
}
