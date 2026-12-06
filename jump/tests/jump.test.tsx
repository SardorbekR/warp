import { expect, mock, test } from 'claude-code/testing'
import type { On, RenderPropsOf, SessionMessage } from 'claude-code'
import type { MockClock, TestBody } from 'claude-code/testing'

// The kit raises no key at the prompt and answers no plugin's scroll of a
// transcript row, so the jumps themselves were checked in Claude Code (its
// fullscreen view). These tests cover the bars, which rows are stops, their
// order, and the row above the prompt.

type Engine = Parameters<TestBody>[0]

const SURFACES = ['terminal', 'desktop'] as const
const REPLY_BAR = '#8da2ff'
const PROMPT_BAR = '#e8a16a'

const BAND = {
  plugin: 'jump',
  component: 'AbovePrompt',
  requestId: 'above-prompt',
  props: {
    hasSurvey: false,
    isCollapsed: false,
    isWorking: false,
    maxRows: 12,
    bodyColumns: 80,
    scroll: { offset: 0, bodyRows: 11 },
    view: {},
  },
} as const

const SCROLLED_UP = { ...BAND.props, view: { isScrolledBack: true } }

// A row id as Claude writes them, numbered.
function id(n: number): string {
  return `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`
}

function row(uuid: string, role: 'user' | 'assistant', text: string, extra: Partial<SessionMessage> = {}): SessionMessage {
  return { uuid, role, text, toolUses: [], ...extra }
}

// Stands for the conversation Claude holds: `$.session.messages` reads, as
// the engine answers them. A row it does not hold refuses an `after` read.
function conversation(on: On, rows: SessionMessage[]) {
  on('session.messages', (_, e) => {
    if (e.after !== undefined) {
      const at = rows.findIndex(held => held.uuid === e.after)
      return { value: at < 0 ? { deny: 'not in this conversation' } : rows.slice(at + 1, at + 1 + 4096) }
    }
    return { value: rows.slice(-(e.last ?? 4096)) }
  })
}

async function drawReply($: Engine, requestId: string, onScreen: { first: number; last: number; of: number } | null) {
  await $.ui.render({
    plugin: 'jump',
    surface: 'terminal',
    component: 'AssistantMessage',
    requestId,
    props: { text: 'reply', isFirstOfReply: true, onScreen },
  })
}

async function drawPrompt($: Engine, requestId: string, onScreen: { first: number; last: number; of: number } | null) {
  await $.ui.render({
    plugin: 'jump',
    surface: 'terminal',
    component: 'UserMessage',
    requestId,
    props: { text: 'prompt', origin: { kind: 'composer' }, isExpanded: false, onScreen },
  })
}

// What the row above the prompt shows once the plugin has caught up.
async function band($: Engine, clock: MockClock, props: RenderPropsOf['AbovePrompt'] = SCROLLED_UP) {
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal', props })
  await clock.advance(500)
  const shown = {
    hasArrows: (await ui.find({ key: 'jump-up' })) !== undefined && (await ui.find({ key: 'jump-down' })) !== undefined,
    position: (await ui.find({ type: 'Text', text: / \/ / }))?.text,
  }
  await ui.unmount()
  return shown
}

test("Claude's replies and the person's prompts get a bar; other rows do not", async ($, on) => {
  mock.clock(on)
  conversation(on, [])
  const barOf = async (ui: { find: (q: { type: string }) => Promise<{ props: Record<string, unknown> } | undefined> }) => {
    const box = await ui.find({ type: 'Box' })
    return box?.props.borderStyle === 'quote' ? box.props.borderColor : undefined
  }
  for (const surface of SURFACES) {
    const reply = await $.ui.mount({
      plugin: 'jump',
      surface,
      component: 'AssistantMessage',
      requestId: `r-${surface}`,
      props: { text: 'Here is the fix.', isFirstOfReply: true },
    })
    expect(await barOf(reply)).toBe(REPLY_BAR)
    expect(await reply.keepsBeneath()).toBe(true)
    await reply.unmount()

    const prompts = [
      { text: 'typed', origin: { kind: 'composer' }, bar: PROMPT_BAR },
      { text: 'from the queue', origin: { kind: 'plugin', name: 'queue', asUser: true }, bar: PROMPT_BAR },
      { text: 'a plugin note', origin: { kind: 'plugin', name: 'other' }, bar: undefined },
      { text: 'saved before stamps', origin: { kind: 'unclassified' }, bar: PROMPT_BAR },
      { text: '<task-notification>done</task-notification>', origin: { kind: 'unclassified' }, bar: undefined },
      { text: 'a background task finished', origin: { kind: 'task-notification' }, bar: undefined },
    ] as const
    for (const [i, prompt] of prompts.entries()) {
      const ui = await $.ui.mount({
        plugin: 'jump',
        surface,
        component: 'UserMessage',
        requestId: `u-${surface}-${i}`,
        props: { text: prompt.text, origin: prompt.origin, isExpanded: false },
      })
      expect(await barOf(ui), prompt.text).toBe(prompt.bar)
      expect(await ui.keepsBeneath()).toBe(true)
      await ui.unmount()
    }

    const fromTeammate = await $.ui.mount({
      plugin: 'jump',
      surface,
      component: 'UserMessage',
      requestId: `t-${surface}`,
      props: { text: 'status', origin: { kind: 'unclassified' }, isExpanded: false, from: { kind: 'teammate', name: 'helper' } as never },
    })
    expect(await barOf(fromTeammate)).toBeUndefined()
    await fromTeammate.unmount()
  }
})

test('the row above the prompt shows only while the main transcript is scrolled up', async ($, on) => {
  const clock = mock.clock(on, { now: 1_000 })
  conversation(on, [row(id(1), 'user', 'first'), row(id(2), 'assistant', 'answer')])
  await drawPrompt($, id(1), { first: 0, last: 0, of: 1 })
  await drawReply($, id(2), { first: 0, last: 2, of: 3 })

  expect(await band($, clock, BAND.props)).toEqual({ hasArrows: false, position: undefined })
  expect(await band($, clock, { ...SCROLLED_UP, view: { isScrolledBack: true, agentId: 'a1' } })).toEqual({
    hasArrows: false,
    position: undefined,
  })
  expect(await band($, clock, { ...SCROLLED_UP, hasSurvey: true })).toEqual({ hasArrows: false, position: undefined })
  expect(await band($, clock)).toEqual({ hasArrows: true, position: '1 / 2' })
})

test('tool calls, tool output, notices, slash commands and the compaction summary are not stops', async ($, on) => {
  const clock = mock.clock(on, { now: 1_000 })
  const toolUse = { tool_use_id: 'toolu_1', name: 'Bash', input: {} } as never
  const toolResult = { tool_use_id: 'toolu_1', text: 'ok', isError: false } as never
  conversation(on, [
    row(id(1), 'user', 'This session is being continued from a previous conversation...'),
    row(id(2), 'user', 'fix the build'),
    row(id(3), 'assistant', 'Running the build first.', { toolUses: [toolUse] }),
    row(id(4), 'user', '', { toolResults: [toolResult] }),
    row(id(5), 'assistant', '', { toolUses: [toolUse] }),
    row(id(6), 'user', '[Request interrupted by user]'),
    row(id(7), 'user', '<task-notification>build done</task-notification>'),
    row(id(8), 'user', '<command-name>/model</command-name>'),
    row(id(9), 'user', 'Caveat: The messages below were generated by the user while running local commands.'),
    row(id(10), 'assistant', 'Done: the build passes.'),
  ])
  await drawReply($, id(10), { first: 0, last: 1, of: 2 })

  // Stops: the prompt and both replies.
  expect((await band($, clock)).position).toBe('3 / 3')
})

test('a row older than the newest 4096 is placed before them as the view reaches it', async ($, on) => {
  const clock = mock.clock(on, { now: 1_000 })
  const rows = Array.from({ length: 4100 }, (_, n) =>
    n % 2 === 0 ? row(id(n), 'user', `question ${n}`) : row(id(n), 'assistant', `answer ${n}`),
  )
  conversation(on, rows)
  await drawReply($, id(4099), { first: 0, last: 1, of: 2 })
  expect((await band($, clock)).position).toBe('4096 / 4096')

  // Scrolled up to row 2: it and row 3 come before the rows read first.
  await drawReply($, id(4099), null)
  await drawPrompt($, id(2), { first: 0, last: 0, of: 1 })
  expect((await band($, clock)).position).toBe('1 / 4098')
})

test('a prompt Claude no longer holds is not a stop', async ($, on) => {
  const clock = mock.clock(on, { now: 1_000 })
  conversation(on, [row(id(1), 'user', 'first'), row(id(2), 'assistant', 'answer')])
  await drawReply($, id(2), { first: 0, last: 1, of: 2 })
  // Typed, then taken back with Esc before Claude kept it.
  await drawPrompt($, id(3), { first: 0, last: 0, of: 1 })
  await drawPrompt($, id(3), null)
  expect((await band($, clock)).position).toBe('2 / 2')
})

test('after a resume, the part before the last compaction keeps its order from the transcript file', async ($, on) => {
  const clock = mock.clock(on, { now: 1_000 })
  // The file holds the whole conversation; Claude's reads start at the summary.
  const old = [row(id(1), 'user', 'old question'), row(id(2), 'assistant', 'old answer')]
  const held = [
    row(id(3), 'user', 'This session is being continued from a previous conversation...'),
    row(id(4), 'user', 'new question'),
    row(id(5), 'assistant', 'new answer'),
  ]
  const file = [...old, ...held]
    .map(r => JSON.stringify({ parentUuid: null, type: r.role, uuid: r.uuid, timestamp: '2026-12-06T00:00:00.000Z', message: { content: r.text } }))
    .join('\n')
  conversation(on, held)
  on('session.info', () => ({ value: { transcriptPath: '/conversation.jsonl' } }))
  on('fs.stat', () => ({ value: { kind: 'file', size: file.length, mtimeMs: 0, isLink: false } }))
  on('fs.read', (_, e) => ({ value: file.slice(e.offset ?? 0, (e.offset ?? 0) + (e.length ?? file.length)) }))

  await drawReply($, id(5), { first: 0, last: 1, of: 2 })
  await drawReply($, id(5), null)
  await drawPrompt($, id(1), { first: 0, last: 0, of: 1 })
  await drawReply($, id(2), { first: 0, last: 1, of: 2 })
  expect((await band($, clock)).position).toBe('1 / 4')
})

test('writes no file unless CLAUDE_JUMP_DEBUG_LOG is set', async ($, on) => {
  const clock = mock.clock(on, { now: 1_000 })
  mock.env(on, {})
  const written: string[] = []
  on('fs.write', (_, e) => {
    written.push(e.path)
    return { value: undefined }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  conversation(on, [row(id(1), 'user', 'first')])
  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true } as never)
  await drawPrompt($, id(1), { first: 0, last: 0, of: 1 })
  await band($, clock)
  expect(written).toEqual([])
})
