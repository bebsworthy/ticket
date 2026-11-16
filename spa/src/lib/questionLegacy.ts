// The decision panel's display model (TCK-paa6) — pure. Questions written
// with the markdown template carry a short `question`, a `context` and
// option `detail`s; older rows are one paragraph with the options' notes
// inline. `displayQuestion` reads both the same way, for display only:
// nothing is written back, and the CLI and markdown keep the stored text.
//
// - First-sentence split (context null or blank): the question is cut
//   after its first `?` followed by more text, else after the first `. `
//   or `! ` that starts a new sentence (an uppercase letter, outside code
//   spans, not an abbreviation, with at least 20 chars left). The head is
//   the title and the rest becomes the context, with `contextNote: "split"`.
// - Legacy "(recommended)": when no option has `recommended: true`, the
//   first option whose text ends in "(recommended)" (any case, optional
//   `*`/`_` around it) gets the flag and loses the suffix
//   (`recommendedNote`), mirroring the markdown input rule (TCK-vhsa).
// - Legacy option detail: an option with no `detail` whose text holds an
//   em or en dash between spaces shows the part before it as the title and
//   the rest as the detail.

import type { QuestionView } from "../api/types.ts";

export interface DisplayOption {
  title: string;
  detail: string | null;
  recommended: boolean;
}

export interface DisplayQuestion {
  title: string;
  context: string | null;
  /** "split": the context is the question's own text after its first
   * sentence (the panel says so). */
  contextNote: "split" | null;
  options: DisplayOption[];
  /** The Recommended badge was read from an old "(recommended)" suffix. */
  recommendedNote: boolean;
}

/** The text the panel shows when the context came from a split. */
export const SPLIT_NOTE =
  "The original question was one paragraph, so everything after its first sentence is shown here as context.";

/** The hint under the cards when the badge came from the option text. */
export const RECOMMENDED_NOTE = 'The "Recommended" badge is read from the old "(recommended)" text in the option.';

const ABBREVIATIONS = new Set(["e.g", "i.e", "etc", "vs", "cf", "mr", "mrs", "ms", "dr", "st", "no", "approx", "fig"]);
const MIN_REST = 20;

/** Where the question splits: the index just past the sentence's end
 * punctuation, or null when it does not. */
function splitAt(text: string): number | null {
  let inCode = false;
  let period: number | null = null;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i]!;
    if (ch === "`") {
      inCode = !inCode;
      continue;
    }
    if (inCode) continue;
    if (ch === "?") {
      if (/^\s+\S/.test(text.slice(i + 1))) return i + 1;
      continue;
    }
    if (period === null && (ch === "." || ch === "!")) {
      const after = text.slice(i + 1);
      if (!/^\s+\p{Lu}/u.test(after) || after.trim().length < MIN_REST) continue;
      if (ch === "." && isAbbreviation(text.slice(0, i))) continue;
      period = i + 1;
    }
  }
  return period;
}

/** Whether the word before a period is an abbreviation ("e.g.", "etc.")
 * or a lone initial ("J. Smith"), not a sentence end. */
function isAbbreviation(head: string): boolean {
  const word = /(\S+)$/.exec(head)?.[1] ?? "";
  const bare = word.replace(/^[("'[]+/, "").toLowerCase();
  return bare.length === 1 || ABBREVIATIONS.has(bare) || bare.includes(".");
}

const RECOMMENDED_SUFFIX = /\s*[*_]*\(recommended\)[*_]*\s*$/i;
const DASH = / [—–] /;

export function displayQuestion(view: Pick<QuestionView, "question" | "context" | "suggestions">): DisplayQuestion {
  let title = view.question.trim();
  let context = view.context && view.context.trim().length > 0 ? view.context : null;
  let contextNote: DisplayQuestion["contextNote"] = null;
  if (context === null) {
    const at = splitAt(title);
    if (at !== null) {
      context = title.slice(at).trim();
      title = title.slice(0, at).trim();
      contextNote = "split";
    }
  }

  const flagged = view.suggestions.some((suggestion) => suggestion.recommended === true);
  let recommendedNote = false;
  const options = view.suggestions.map((suggestion): DisplayOption => {
    let text = suggestion.text;
    let recommended = suggestion.recommended === true;
    if (!flagged && !recommendedNote && RECOMMENDED_SUFFIX.test(text)) {
      const stripped = text.replace(RECOMMENDED_SUFFIX, "");
      if (stripped.trim().length > 0) {
        text = stripped;
        recommended = true;
        recommendedNote = true;
      }
    }
    let detail = suggestion.detail && suggestion.detail.trim().length > 0 ? suggestion.detail : null;
    if (detail === null) {
      const dash = DASH.exec(text);
      if (dash) {
        const head = text.slice(0, dash.index).trim();
        const rest = text.slice(dash.index + dash[0].length).trim();
        if (head.length > 0 && rest.length > 0) {
          text = head;
          detail = rest;
        }
      }
    }
    return { title: text.trim(), detail, recommended };
  });

  return { title, context, contextNote, options, recommendedNote };
}
