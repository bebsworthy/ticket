import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register } from 'claude-code'

import type { Index, Mention } from '../types'
import { BASE, hasUnknownQuestion, idsIn, linkify } from './links'

const SHOWN = 8
const index = atom({ plugin: 'ticket-links', key: 'index' } as const, { codes: [], questions: {} }, { shape: 'index-1' })
const mentions = atom({ plugin: 'ticket-links', key: 'mentions' } as const, [], { shape: 'mentions-1' })

// The local ticket server; down or unreadable is simply nothing to link.
async function get<T>($: EngineInterface, path: string): Promise<T | null> {
  try {
    const { ok, text } = await $.http.fetch(`${BASE}/api${path}`)

    return ok ? ((JSON.parse(text) as { data: T }).data ?? null) : null
  } catch {
    return null
  }
}

async function loadCodes($: EngineInterface): Promise<void> {
  const rows = await get<{ shortcode: string }[]>($, '/projects')

  if (rows !== null) {
    await update($, index, (old: Index) => ({ ...old, codes: rows.map(row => row.shortcode) }))
  }
}

async function loadQuestions($: EngineInterface): Promise<void> {
  const data = await get<{ rows: { id: string; project: string }[] }>(
    $,
    '/questions?status=open&status=answered&status=resolved',
  )

  if (data !== null) {
    const questions = Object.fromEntries(data.rows.map(row => [row.id, row.project]))
    await update($, index, (old: Index) => ({ ...old, questions }))
  }
}

async function describe($: EngineInterface, hit: { id: string; url: string }): Promise<Mention | null> {
  if (hit.id.startsWith('q-')) {
    return { ...hit, title: 'question', status: '' }
  }

  const code = hit.id.slice(0, hit.id.lastIndexOf('-'))
  const data = await get<{ ticket: { title: string; status: string } }>($, `/projects/${code}/tasks/${hit.id}`)

  return data === null ? null : { ...hit, title: data.ticket.title, status: data.ticket.status }
}

// One call on an app server; its text, or a throw saying why not.
async function app($: EngineInterface, server: string, tool: string, args: Record<string, unknown>): Promise<string> {
  const { isError, content } = await $.mcp.call(server, tool, args)
  const text = content.map(block => ('text' in block ? String(block.text) : '')).join('')

  if (isError) {
    throw new Error(text)
  }

  return text
}

/** The open browser tab that already shows the ticket app, the front one first. */
export function ticketTab(listing: string): string | null {
  try {
    const { tabs } = JSON.parse(listing.slice(0, listing.lastIndexOf('}') + 1)) as {
      tabs: { tabId: string; origin: string; isActive: boolean }[]
    }
    const ours = tabs.filter(tab => tab.origin === BASE)

    return (ours.find(tab => tab.isActive) ?? ours[0])?.tabId ?? null
  } catch {
    return null
  }
}

async function openInPane($: EngineInterface, url: string): Promise<void> {
  const tabId = ticketTab(await app($, 'Claude_Browser', 'tabs_context', {}).catch(() => ''))
  // A tab that will not leave (unsaved edits) keeps its page: a new one opens.
  const isReused =
    tabId !== null &&
    (await app($, 'Claude_Browser', 'navigate', { url, tabId }).then(
      () => true,
      () => false,
    ))

  if (isReused) {
    await app($, 'Claude_Browser', 'tabs_select', { tabId })
  } else {
    await app($, 'Claude_Browser', 'preview_start', { url })
  }

  // Loading a page does not bring up a hidden pane.
  await app($, 'ccd_view', 'show_pane', { pane: 'preview' }).catch(error =>
    $.ui.toast(`Opened, but the browser pane stayed hidden: ${String(error).slice(0, 100)}`),
  )
}

// The right-click row's action: the built-in browser on desktop, else (or if it
// refuses, said in a toast) the default browser.
async function openUrl($: EngineInterface, url: string, surface: string): Promise<void> {
  if (surface === 'desktop') {
    try {
      return await openInPane($, url)
    } catch (error) {
      $.ui.toast(`Built-in browser: ${String(error).slice(0, 120)}`)
    }
  }

  await $.process.run(['open', url])
}

/** Text as markdown that draws as written: a title is data, not markup. */
function escape(text: string): string {
  return text.replace(/[\\`*_{}[\]()#+!|<>~&]/g, '\\$&')
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    const result = await next(e)
    await Promise.all([loadCodes($), loadQuestions($)])

    return result
  })

  on('turn.complete', async ($, e, next) => {
    const result = await next(e)

    if (e.agentId === undefined) {
      await loadCodes($)

      if (hasUnknownQuestion(e.answer, await read($, index))) {
        await loadQuestions($)
      }

      const hits = idsIn(e.answer, await read($, index)).slice(0, 30)
      const found = await Promise.all(hits.map(hit => describe($, hit)))
      await update($, mentions, () => found.filter((one): one is Mention => one !== null))
    }

    return result
  })

  on('ui.render', { component: 'AssistantMessage' }, async ($, e, next) => {
    // The server is on this machine: a phone cannot open its links.
    if (e.surface === 'mobile') {
      return next(e)
    }

    const text = linkify(e.props.text, await read($, index))

    return next(text === e.props.text ? e : { ...e, props: { ...e.props, text } })
  })

  // A click follows the person's link setting; this is the explicit way to the
  // built-in browser, whatever that setting says.
  on('ui.render', { component: 'ContextMenu' }, ($, e, next) => {
    const href = e.props.link?.href

    if (href === undefined || !href.startsWith(`${BASE}/`)) {
      return next(e)
    }

    const { Box, Button } = $.ui.resolve(e)

    return (
      <Box flexDirection="column">
        <Button key="built-in" onPress={press => openUrl($, href, press.surface)}>
          Open in built-in browser
        </Button>
      </Box>
    )
  })

  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    const list = await read($, mentions)

    if (e.surface === 'mobile' || e.props.hasSurvey || e.props.isWorking || list.length === 0) {
      return next(e)
    }

    const { Box, Button, Markdown, Text } = $.ui.resolve(e)
    // Plain markdown links, so a click does what one in the chat does: the
    // surface opens it by the person's own link setting.
    const lines = list.slice(0, SHOWN).map(one => {
      const label = one.status === '' ? one.title : `${one.title} · ${one.status}`

      return `- [${one.id}](${one.url}) ${escape(label)}`
    })

    return (
      <Box flexDirection="column">
        <Markdown text={lines.join('\n')} />
        <Box>
          {list.length > SHOWN && <Text dimColor>{`+${list.length - SHOWN} more in the message `}</Text>}
          <Button key="hide" label="Hide" onPress={() => update($, mentions, () => [])} />
        </Box>
      </Box>
    )
  })
}
