import type { Index } from '../types'

export const BASE = 'http://127.0.0.1:7878'

// A ticket id (hash of 4+ with a letter, or a legacy number) or a question id,
// standing alone: not inside a word, a path or a longer id.
const ID =
  /(?<![\w/.-])(?:([A-Z][A-Z0-9]+)-((?=[0-9]*[a-z])[0-9a-hjkmnp-tv-z]{4,}|\d{4,})|(q-(?=[0-9]*[a-z])[0-9a-hjkmnp-tv-z]{7,}))(?![\w/-])/g

// What is never touched: fenced blocks, existing links and images, bare URLs,
// HTML tags. Inline code is captured so a span that is only an id still links.
const PART =
  /(^[ \t]*(`{3,}|~{3,})[^\n]*\n[\s\S]*?(?:^[ \t]*\2[ \t]*$|$(?![\s\S])))|(!?\[[^\]\n]*\](?:\([^)\n]*\)|\[[^\]\n]*\]))|(<[^>\n]+>)|(https?:\/\/[^\s)>\]]+)|(`+)([^\n]*?)\6(?!`)/gm

export function urlFor(match: RegExpMatchArray | RegExpExecArray, index: Index): string | null {
  const [, code, suffix, question] = match

  if (question !== undefined) {
    const owner = index.questions[question]

    return owner === undefined ? null : `${BASE}/${owner}/q/${question}`
  }

  return code !== undefined && index.codes.includes(code) ? `${BASE}/${code}/t/${code}-${suffix}` : null
}

function linkPlain(text: string, index: Index): string {
  return text.replace(ID, (...args) => {
    const match = args as unknown as RegExpMatchArray
    const url = urlFor(match, index)

    return url === null ? match[0]! : `[${match[0]}](${url})`
  })
}

/** `text` with every known id written as a markdown link. */
export function linkify(text: string, index: Index): string {
  let out = ''
  let at = 0

  for (const part of text.matchAll(PART)) {
    const start = part.index ?? 0
    out += linkPlain(text.slice(at, start), index)
    const [whole] = part
    const code = part[7]

    if (code !== undefined) {
      const inner = [...code.trim().matchAll(ID)]
      const only = inner.length === 1 && inner[0]![0] === code.trim() ? urlFor(inner[0]!, index) : null
      out += only === null ? whole : `[${whole}](${only})`
    } else {
      out += whole
    }

    at = start + whole.length
  }

  return out + linkPlain(text.slice(at), index)
}

/** Each known id in `text`, once, in order, wherever it stands. */
export function idsIn(text: string, index: Index): { id: string; url: string }[] {
  const found = new Map<string, string>()

  for (const match of text.replace(/https?:\/\/[^\s)>\]]+/g, url => ` ${url.split('/').pop()} `).matchAll(ID)) {
    const url = urlFor(match, index)

    if (url !== null) {
      found.set(match[0], url)
    }
  }

  return [...found].map(([id, url]) => ({ id, url }))
}

export function hasUnknownQuestion(text: string, index: Index): boolean {
  return [...text.matchAll(ID)].some(match => match[3] !== undefined && index.questions[match[3]] === undefined)
}
