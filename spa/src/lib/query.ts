// The query language in the find field (TCK-yj16, SPEC §6 "Query"): is what
// is typed a query, and what the server is asked then. The server reads the
// query; this reads no further than where its terms begin and end
// (`tests/fixtures/query-terms.json` holds both to the same reading).

import table from "./queryKeys.json";

/** The table of keys, pinned to the server's (`query/keys.rs`). */
export const QUERY_KEYS = table.keys;
/** The values of the keys that take a time. */
export const QUERY_TIME = table.time;

const names = new Set(QUERY_KEYS.map((key) => key.name));
/** What Rust's `char::is_whitespace` takes: not JavaScript's `\s`. */
const SPACE = /\p{White_Space}/u;

const quoted = (word: string): string => `"${word.replace(/[\\"]/g, "\\$&")}"`;

/** The query in `text`, or null: plain words. One term with a known key
 * makes it one; a word with a colon and any other key is text (`http://…`,
 * `TODO:`), which the server takes only in quotes. */
export function queryIn(text: string): string | null {
  let at = 0;
  const until = (...stop: string[]): void => {
    while (at < text.length && !SPACE.test(text[at]!) && !stop.includes(text[at]!)) at += 1;
  };
  const quotes = (): void => {
    for (at += 1; at < text.length && text[at] !== '"'; at += 1) {
      if (text[at] === "\\" && (text[at + 1] === '"' || text[at + 1] === "\\")) at += 1;
    }
    at += 1;
  };
  let found = false;
  let sent = "";
  while (at < text.length) {
    if (SPACE.test(text[at]!)) {
      sent += text[at];
      at += 1;
      continue;
    }
    const start = at;
    if (text[at] === "-") at += 1;
    const word = at;
    if (text[at] === '"') {
      quotes();
      until();
    } else {
      until(":");
      if (text[at] === ":" && names.has(text.slice(word, at).toLowerCase())) {
        found = true;
        do {
          at += 1; // the colon, or a comma
          if (text[at] === '"') quotes();
          until(",");
        } while (text[at] === ",");
      } else if (text[at] === ":") {
        until();
        sent += text.slice(start, word) + quoted(text.slice(word, at));
        continue;
      }
    }
    sent += text.slice(start, at);
  }
  return found ? sent.trim() : null;
}
