// TCK-0128 e2e helper: ticket ids are random hash ids (`EDT-k3v9`), so a
// spec can no longer hard-code the id `ticket task new` prints. Specs keep
// writing the legacy-looking ids they always wrote (`EDT-0001` = the first
// ticket created in project EDT, `EDT-0002` the second, …) as
// PLACEHOLDERS: `learn` records each real id as it is created, `real`
// rewrites every placeholder inside a string (CLI args, stdin, URLs, test
// ids, expected text) to its real id. A placeholder followed by a digit or
// a lowercase letter is a different token and is left alone.
//
// Never use a placeholder for a deliberately LEGACY id (an alias seeded by
// a `was:` line on adoption) — spell those literally.

export class Ids {
  private pairs: Array<[string, string]> = [];

  /** Record a freshly created real id under its project's next
   * placeholder; returns the placeholder. */
  learn(realId: string): string {
    const id = realId.trim();
    const known = this.pairs.find(([, real]) => real === id);
    if (known) return known[0];
    const code = id.slice(0, id.lastIndexOf("-"));
    const n = this.pairs.filter(([p]) => p.slice(0, p.lastIndexOf("-")) === code).length + 1;
    const placeholder = `${code}-${String(n).padStart(4, "0")}`;
    this.pairs.push([placeholder, id]);
    return placeholder;
  }

  /** Learn from `task new` stdout (first line) or a JSON envelope. */
  learnOutput(stdout: string): string {
    const text = stdout.trimStart();
    if (text.startsWith("{")) {
      const body = JSON.parse(text) as { data: { id?: string; ticket?: { id: string } } };
      return this.learn(body.data.id ?? body.data.ticket!.id);
    }
    return this.learn(text.split("\n")[0]!);
  }

  /** TCK-0131/TCK-5yyv: comment, question and asset ids are random too
   * (`q-7k2m9xq`) — learn every one `stdout` names (a `question add` table,
   * a `comment add` block, an `asset add` line), in order, as the six-digit legacy-looking placeholders
   * (`q-000001` = the first question learned). */
  learnDiscussion(stdout: string): void {
    for (const match of stdout.matchAll(/(?<![A-Za-z0-9-])([acq])-([0-9a-z]{7,})(?![0-9a-z])/g)) {
      const id = match[0];
      if (/^[0-9]+$/.test(match[2]!)) continue;
      if (this.pairs.some(([, real]) => real === id)) continue;
      const code = match[1]!;
      const n = this.pairs.filter(([p]) => p.startsWith(`${code}-`)).length + 1;
      this.pairs.push([`${code}-${String(n).padStart(6, "0")}`, id]);
    }
  }

  /** The real id behind one placeholder. */
  id(placeholder: string): string {
    const hit = this.pairs.find(([p]) => p === placeholder);
    if (!hit) throw new Error(`unknown placeholder ${placeholder}`);
    return hit[1];
  }

  /** Rewrite every placeholder in `text` to its real id. */
  real(text: string): string {
    let out = text;
    for (const [placeholder, realId] of this.pairs) {
      const escaped = placeholder.replace(/[.*+?^${}()|[\]\\-]/g, "\\$&");
      out = out.replace(new RegExp(`(?<![A-Za-z0-9-])${escaped}(?![0-9a-z])`, "g"), realId);
    }
    return out;
  }

  /** `real` over every element (argv). */
  args(args: string[]): string[] {
    return args.map((arg) => this.real(arg));
  }
}

/** Is `args` a `comment add` / `question add` / `asset add` invocation? */
export function isDiscussionAdd(args: string[]): boolean {
  return args.some(
    (arg, index) => ["comment", "question", "asset"].includes(arg) && args[index + 1] === "add",
  );
}

/** Is `args` a `task new` invocation (whose stdout line 1 is the id)? */
export function isTaskNew(args: string[]): boolean {
  const index = args.indexOf("task");
  return index >= 0 && args[index + 1] === "new";
}
