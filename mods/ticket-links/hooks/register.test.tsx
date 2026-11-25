import { expect, test } from 'claude-code/testing'

import { idsIn, linkify } from './links'

const INDEX = { codes: ['TCK', 'AF'], questions: { 'q-ca1cyjb': 'WLO' } }
const T = 'http://127.0.0.1:7878'

test('ids become links, and nothing else does', async () => {
  const link = (text: string) => linkify(text, INDEX)
  expect(link('see TCK-9hkw.')).toBe(`see [TCK-9hkw](${T}/TCK/t/TCK-9hkw).`)
  expect(link('`AF-00krg`, TCK-0042')).toBe(`[\`AF-00krg\`](${T}/AF/t/AF-00krg), [TCK-0042](${T}/TCK/t/TCK-0042)`)
  expect(link('TCK-mapk `TCK-mapks`')).toBe(
    `[TCK-mapk](${T}/TCK/t/TCK-mapk) [\`TCK-mapks\`](${T}/TCK/t/TCK-mapks)`,
  )
  expect(link('(q-ca1cyjb)')).toBe(`([q-ca1cyjb](${T}/WLO/q/q-ca1cyjb))`)
  expect(link('| TCK-9hkw | **TCK-1qaa** |')).toBe(
    `| [TCK-9hkw](${T}/TCK/t/TCK-9hkw) | **[TCK-1qaa](${T}/TCK/t/TCK-1qaa)** |`,
  )

  for (const same of [
    'mapk mapks the server has recent changes, safe-keep',
    'XYZ-9hkw q-zzzzzz1 UTF-8 SHA-256',
    '`ticket task TCK-9hkw`',
    '[TCK-9hkw](http://x/y)',
    'http://127.0.0.1:7878/TCK/t/TCK-9hkw',
    'docs/tasks/TCK-9hkw-Search_Finds/ticket.md',
    '```sh\nticket task TCK-9hkw\n```',
    '~~~\nTCK-9hkw',
  ]) {
    expect(link(same)).toBe(same)
  }

  expect(link('```\nTCK-9hkw\n```\nTCK-1qaa')).toBe('```\nTCK-9hkw\n```\n' + `[TCK-1qaa](${T}/TCK/t/TCK-1qaa)`)
})

test('each id is listed once', async () => {
  const ids = idsIn(`TCK-9hkw \`TCK-9hkw\` [x](${T}/TCK/t/TCK-1qaa) q-ca1cyjb`, INDEX).map(one => one.id)
  expect(ids.join()).toBe('TCK-9hkw,TCK-1qaa,q-ca1cyjb')
})

test('a finished turn fills the box with links, hide clears it, the menu opens the pane', async ($, on) => {
  let state: Record<string, { value: unknown; version: number }> = {}
  const opened: string[] = []
  on('state.get', (_, e) => ({ value: state[e.key] ?? { value: undefined, version: 0 } }) as never)
  on('state.set', (_, e) => {
    const version = (state[e.key]?.version ?? 0) + 1
    state = { ...state, [e.key]: { value: e.value, version } }

    return { value: { isSet: true, version } } as never
  })
  on('http.fetch', (_, e) => {
    const data = e.url.endsWith('/projects')
      ? [{ shortcode: 'TCK' }]
      : e.url.includes('/questions')
        ? { rows: [{ id: 'q-ca1cyjb', project: 'WLO' }] }
        : { ticket: { title: 'Search *by* [id](x)', status: 'backlog' } }

    return { value: { status: 200, ok: true, headers: {}, text: JSON.stringify({ ok: true, data }) } } as never
  })
  let isDown = false
  let isStuck = false
  let tabs: { tabId: string; origin: string; isActive: boolean }[] = []
  on('mcp.call', (_, e) => {
    const args = e.args as { url?: string; tabId?: string; pane?: string }
    const listing = `${JSON.stringify({ browserOpen: true, tabs })}\nThe Browser pane is currently hidden.`

    if (e.tool === 'tabs_context') {
      return { value: { content: [{ type: 'text', text: listing }], isError: false } } as never
    }

    const isError = isDown || (isStuck && e.tool === 'navigate')
    if (!isError) opened.push([e.tool, args.tabId, args.url, args.pane].filter(Boolean).join(' '))

    return { value: { content: [{ type: 'text', text: 'x' }], isError } } as never
  })
  on('ui.toast', () => ({ value: undefined }) as never)
  on('process.run', (_, e) => {
    opened.push(e.argv.join(' '))

    return { value: { exitCode: 0, stdout: '', stderr: '' } } as never
  })
  on('turn.complete', (_, e) => ({ text: e.answer }) as never)
  on('ui.render', ($, e) => {
    const { Text } = $.ui.resolve(e)

    return <Text>engine</Text>
  })

  await $.turn.complete({ answer: 'Filed TCK-9hkw and q-ca1cyjb', durationMs: 1, isAborted: false, turnId: 't', reason: 'answered' } as never)

  const BAND = {
    plugin: 'ticket-links',
    surface: 'desktop',
    component: 'AbovePrompt',
    requestId: 'band',
    props: { hasSurvey: false, isCollapsed: false, isWorking: false, maxRows: 20, bodyColumns: 80, scroll: { offset: 0, bodyRows: 20 }, view: {} },
  }
  let ui = await $.ui.mount(BAND as never)

  // The box: links the surface opens itself, the title kept as text.
  expect((await ui.find({ type: 'Markdown' } as never))?.props.text).toBe(
    `- [TCK-9hkw](${T}/TCK/t/TCK-9hkw) Search \\*by\\* \\[id\\]\\(x\\) · backlog\n- [q-ca1cyjb](${T}/WLO/q/q-ca1cyjb) question`,
  )
  expect(opened.length).toBe(0)
  await ui.press({ key: 'hide' } as never)
  // The stand-in state redraws nothing by itself: mount again to read it.
  await ui.unmount()
  ui = await $.ui.mount(BAND as never)
  expect(await ui.find({ type: 'Markdown' } as never)).toBe(undefined)
  await ui.unmount()

  const ticket = `${T}/TCK/t/TCK-9hkw`
  const menu = await $.ui.mount({
    plugin: 'ticket-links',
    surface: 'desktop',
    component: 'ContextMenu',
    props: { link: { href: ticket } },
  } as never)
  const press = async (key: string) => {
    opened.length = 0
    await menu.press({ key } as never)

    return opened.join(' | ')
  }
  const fresh = `preview_start ${ticket} | show_pane preview`
  expect(await press('built-in')).toBe(fresh)
  tabs = [
    { tabId: 'a', origin: 'https://example.com', isActive: true },
    { tabId: 'b', origin: T, isActive: false },
  ]
  expect(await press('built-in')).toBe(`navigate b ${ticket} | tabs_select b | show_pane preview`)
  isStuck = true
  expect(await press('built-in')).toBe(fresh)
  isDown = true
  expect(await press('built-in')).toBe(`open ${ticket}`)
  await menu.unmount()
})
