import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register, SessionMessage } from 'claude-code'

import type { JumpPosition } from '../types'

// Stops are the blocks of Claude's prose (each part of a reply between tool
// calls) and the person's own prompts. Tool calls, their output and diffs are
// never stops. Each stop gets a colored bar on its left.
//
// Option+Up / Option+Down at the prompt (meta+up / meta+down to Claude) moves
// the transcript so the previous / next stop starts at the top of the view.
// After such a jump, plain Up and Down keep jumping until Esc or any other
// key, or until the view is moved back to the bottom some other way. Down
// past the last stop goes to the bottom and ends it. While the view is
// scrolled up, a row above the prompt shows clickable arrows and the position.
//
// Claude moves its transcript for a plugin only while the plugin answers the
// person's own input (a key at the prompt, a Button press), so every jump
// starts from one of those. A key hook has 50 ms, its own calls included, so
// the key path reads nothing: what it needs is kept up to date beside drawing.

type $ = EngineInterface
// What a transcript row is: a block of Claude's prose, the person's own
// prompt, or anything else.
type Kind = 'reply' | 'prompt' | 'other'
type Spot = { first: number; last: number; of: number }
// A stop and its place: its row's position in the transcript.
type Stop = { id: string; place: number }
// A row the view shows, by its place.
type Seen = { id: string; place: number; spot: Spot; seq: number }
type Outcome = 'moved' | 'bottom' | 'none' | 'unscrollable'

const REPLY_BAR = '#8da2ff'
const PROMPT_BAR = '#e8a16a'
// The most rows one read of the transcript returns.
const READ_ROWS = 4096
// The most reads a walk back from an old row takes.
const MAX_WALK = 16
// The most stops one key press tries when Claude has nothing drawn for them.
const MAX_TRIES = 4
// How long after a jump Claude may still be drawing rows around its stop.
const SETTLE_MS = 1000
// Claude's answers to a scroll it does not make.
const NOT_DRAWN = 'nothing drawn under that requestId'
const NOT_SCROLLABLE = 'transcript not scrollable here'
// Rows from before a compaction come first: their place is this plus their
// order in the transcript file.
const HISTORY_BASE = -1e9
// One read of the transcript file, and what a read keeps of the one before
// it so that a match cut at the edge is found whole.
const FILE_CHUNK = 1 << 20
const FILE_OVERLAP = 128
// A tool call's id and a transcript row's own id, in the file's order. A
// row's id is the `uuid` key just before its `timestamp`.
const FILE_PATTERN = /"id":"(toolu_[0-9A-Za-z_-]+)"|"uuid":"([0-9a-f-]{36})","timestamp":"/g
const SUMMARY_START = 'This session is being continued'
// How user rows that are not the person's words start, for rows Claude has
// not drawn yet. A drawn row is told apart by where Claude says it came from.
const NOT_PROMPTS = [
  '[Request interrupted',
  SUMMARY_START,
  'Base directory for this skill:',
  'Caveat: ',
]

const position = atom({ plugin: 'jump', key: 'position' } as const, {
  at: 0,
  of: 0,
  isJumping: false,
} as JumpPosition)

// Module values start over at a reload: they are rebuilt from what Claude
// draws next and from the transcript.

// What Claude drew for each message row, by its id.
const drawn = new Map<string, Kind>()
// What each transcript row not drawn yet likely is, from its text.
const guessed = new Map<string, Kind>()
// The order message rows were first drawn in, for rows not read yet.
const drawnAt = new Map<string, number>()
let drawCount = 0
// Rows first drawn while the view was scrolled up: older rows coming into
// view, not new ones, so they wait for a read to place them.
const drawnBack = new Set<string>()
// Which rows of each drawn message, tool call or tool group the view shows,
// as Claude last reported them (null while outside the view), and when that
// report last changed. Keyed by message id or tool_use_id.
const spots = new Map<string, Spot | null>()
const spotSeq = new Map<string, number>()
let seq = 0
// The ids whose last report put them in the view.
const visible = new Set<string>()
// Whether Claude reports what its view shows: only its fullscreen view does.
let hasViewport = false

// Transcript rows by id, oldest first, with no gap, up to the newest row read.
let rows: string[] = []
let rowPos = new Map<string, number>()
// The transcript row that holds each tool call, by tool_use_id.
const toolRow = new Map<string, string>()
let lastRow: string | undefined
let reading: Promise<void> | null = null
let needsRead = false
// drawCount when the last finished read began: a row drawn before then is
// in the transcript the read saw, or older than it, or gone.
let readFrom = 0
// Rows Claude has nothing drawn for, or no longer holds.
const dropped = new Set<string>()

// After a resume, Claude still shows the rows from before the conversation's
// last compaction, but the transcript reads above no longer hold them: their
// order comes from the transcript file, read once, then only what is added.
const history = new Set<string>()
const fileOrder = new Map<string, number>()
const fileTool = new Map<string, number>()
type FileScan = { path: string; offset: number; order: number; tail: string; tools: string[] }
let fileScan: FileScan | null = null
// The file order of the oldest row the transcript reads hold: rows before it
// are from before the compaction.
let historyEnd = -Infinity
// Whether the conversation was compacted, so rows the reads lack may be older.
let hasSummary = false

// The stop the last jump put at the top of the view, until the view moves
// some other way.
let cursor: string | null = null
let cursorSpot: Spot | null = null
let cursorAt = 0
// The stop a jump still under way goes to, and how many jumps began: a press
// while Claude is still moving the view goes on from that stop.
let flying: string | null = null
let jumps = 0
let isJumping = false
let isScrolledBack = false
// Whether the transcript on screen is one agent's (opened from the tasks
// list): it holds none of the stops, so switching to or from it ends the
// jumping.
let isAgentView = false
// Counts the view's moves to and from the bottom: Claude can report the
// bottom for a moment while rows are added above the view.
let flips = 0
// When the view was last scrolled up.
let backAt = 0
let positionTimer = false

// undefined until the session starts; null when debugging is off.
let debugPath: string | null | undefined
const debugLines: string[] = []

// With CLAUDE_JUMP_DEBUG_LOG set to a file path, the last 400 lines of what
// the plugin saw and did go to that file. Lines from before the session
// starts (the first drawing of a resumed conversation) are kept until then.
function debug($: $, line: string) {
  if (debugPath === null) {
    return
  }
  debugLines.push(`${Date.now()} ${line}`)
  if (debugLines.length > 400) {
    debugLines.splice(0, debugLines.length - 400)
  }
  if (debugPath !== undefined) {
    void $.fs.write(debugPath, debugLines.join('\n') + '\n').catch(() => undefined)
  }
}

// The person's own words: typed, sent from Remote Control or a Slack ping,
// or sent by a plugin as theirs (the queue plugin's held prompts).
// `unclassified` is how Claude shows prompts saved before it stamped where a
// prompt came from (older conversations); system notices of that kind start
// with a tag, and messages from other agents name who sent them.
function isPersonPrompt(
  origin: { kind: string; asUser?: boolean },
  text: string,
  hasSender: boolean,
): boolean {
  switch (origin.kind) {
    case 'composer':
    case 'bridge':
    case 'slack-ping':
      return true
    case 'plugin':
      return origin.asUser === true
    case 'unclassified':
      return !hasSender && !text.trimStart().startsWith('<')
    default:
      return false
  }
}

function guess(row: SessionMessage): Kind {
  const text = row.text.trimStart()
  if (row.role === 'assistant') {
    return text === '' ? 'other' : 'reply'
  }
  if ((row.toolResults?.length ?? 0) > 0 || text === '') {
    return 'other'
  }
  if (text.startsWith('<')) {
    // Notices, and the person's slash commands, which Claude draws as rows
    // of their own, not as a message.
    return 'other'
  }
  return NOT_PROMPTS.some(start => text.startsWith(start)) ? 'other' : 'prompt'
}

function kindOf(id: string): Kind | undefined {
  return drawn.get(id) ?? guessed.get(id)
}

function isStop(id: string): boolean {
  const kind = kindOf(id)
  return (kind === 'reply' || kind === 'prompt') && !dropped.has(id)
}

function forget() {
  drawn.clear()
  guessed.clear()
  drawnAt.clear()
  drawCount = 0
  drawnBack.clear()
  spots.clear()
  spotSeq.clear()
  visible.clear()
  rows = []
  rowPos = new Map()
  toolRow.clear()
  lastRow = undefined
  readFrom = 0
  dropped.clear()
  history.clear()
  fileOrder.clear()
  fileTool.clear()
  fileScan = null
  historyEnd = -Infinity
  hasSummary = false
  cursor = null
  cursorSpot = null
  flying = null
  isJumping = false
}

function learn(row: SessionMessage) {
  if (row.uuid === undefined) {
    return
  }
  guessed.set(row.uuid, guess(row))
  dropped.delete(row.uuid)
  if (row.role === 'user' && row.text.trimStart().startsWith(SUMMARY_START)) {
    hasSummary = true
  }
  for (const use of row.toolUses) {
    toolRow.set(use.tool_use_id, row.uuid)
  }
}

// Reads the rows added since the last read, or the newest rows whole.
async function readOnce($: $): Promise<boolean> {
  let fresh = lastRow === undefined ? undefined : await $.session.messages({ after: lastRow })
  if (fresh === undefined || !Array.isArray(fresh)) {
    // The first read, or the row read from is gone (a rewind, a compaction).
    const whole = await $.session.messages({ last: READ_ROWS })
    if (!Array.isArray(whole)) {
      return false
    }
    rows = []
    rowPos = new Map()
    guessed.clear()
    lastRow = undefined
    fresh = whole
  }
  for (;;) {
    for (const row of fresh) {
      if (row.uuid === undefined || rowPos.has(row.uuid)) {
        continue
      }
      rowPos.set(row.uuid, rows.length)
      rows.push(row.uuid)
      learn(row)
      lastRow = row.uuid
    }
    if (fresh.length < READ_ROWS || lastRow === undefined) {
      return true
    }
    const more = await $.session.messages({ after: lastRow })
    if (!Array.isArray(more)) {
      return true
    }
    fresh = more
  }
}

// Places drawn rows the reads did not hold: a row older than the newest
// READ_ROWS (drawn as the view went up) is joined in front of the rows read;
// a row Claude no longer holds (a prompt it took back) is dropped.
async function walkBack($: $) {
  const denied: string[] = []
  for (const id of [...drawn.keys()]) {
    if (rowPos.has(id) || dropped.has(id) || history.has(id) || (drawnAt.get(id) ?? 0) >= readFrom) {
      continue
    }
    const chain = [id]
    let joinAt = -1
    let isNewer = false
    let isDenied = false
    for (let reads = 0; reads < MAX_WALK; reads++) {
      const from = chain[chain.length - 1] ?? id
      const batch = await $.session.messages({ after: from })
      if (!Array.isArray(batch)) {
        isDenied = reads === 0
        break
      }
      for (const row of batch) {
        if (row.uuid === undefined) {
          continue
        }
        const at = rowPos.get(row.uuid)
        if (at !== undefined) {
          joinAt = at
          break
        }
        chain.push(row.uuid)
        learn(row)
      }
      if (joinAt >= 0) {
        break
      }
      if (batch.length < READ_ROWS) {
        // Came to the newest row without meeting a row read: the row is newer
        // than the last read; the next read takes it.
        isNewer = true
        break
      }
    }
    if (joinAt >= 0) {
      rows.splice(joinAt, 0, ...chain)
      rowPos = new Map(rows.map((row, i) => [row, i]))
      debug($, `joined ${chain.length} rows before row ${joinAt}`)
    } else if (isDenied) {
      denied.push(id)
    } else if (!isNewer) {
      dropped.add(id)
      debug($, `dropped ${id.slice(0, 8)}`)
    }
  }
  if (denied.length > 0) {
    await placeHistory($, denied)
  }
}

// Rows the transcript reads refuse to read from: rows from before the last
// compaction that Claude still shows, or rows it no longer holds.
async function placeHistory($: $, ids: string[]) {
  if (hasSummary) {
    try {
      await scanFile($)
    } catch (error) {
      debug($, `transcript file not read: ${String(error)}`)
    }
  }
  historyEnd = Infinity
  for (const row of rows) {
    const order = fileOrder.get(row)
    if (order !== undefined && order < historyEnd) {
      historyEnd = order
    }
  }
  for (const id of ids) {
    const order = fileOrder.get(id)
    if (order !== undefined && order < historyEnd) {
      history.add(id)
    } else {
      dropped.add(id)
      debug($, `dropped ${id.slice(0, 8)}`)
    }
  }
  debug($, `history ${history.size} rows`)
}

// Reads the transcript file from where the last scan stopped, noting the
// order of every row's id and the row of every tool call.
async function scanFile($: $) {
  const { transcriptPath } = await $.session.info()
  if (transcriptPath === '') {
    return
  }
  const { size } = await $.fs.stat(transcriptPath)
  if (fileScan === null || fileScan.path !== transcriptPath || size < fileScan.offset) {
    fileScan = { path: transcriptPath, offset: 0, order: 0, tail: '', tools: [] }
    fileOrder.clear()
    fileTool.clear()
  }
  const scan = fileScan
  while (scan.offset < size) {
    const length = Math.min(FILE_CHUNK, size - scan.offset)
    const text = await $.fs.read(transcriptPath, { offset: scan.offset, length })
    scan.offset += length
    const data = scan.tail + text
    for (const match of data.matchAll(FILE_PATTERN)) {
      if (match.index + match[0].length <= scan.tail.length) {
        // Found whole in the read before.
        continue
      }
      const [, tool, row] = match
      if (tool !== undefined) {
        scan.tools.push(tool)
      } else if (row !== undefined && !fileOrder.has(row)) {
        const order = scan.order++
        fileOrder.set(row, order)
        for (const id of scan.tools) {
          if (!fileTool.has(id)) {
            fileTool.set(id, order)
          }
        }
        scan.tools = []
      }
    }
    scan.tail = data.slice(-FILE_OVERLAP)
  }
}

// Asks for a read; reads run one at a time, beside drawing.
function requestRead($: $) {
  needsRead = true
  if (reading !== null) {
    return
  }
  reading = (async () => {
    try {
      while (needsRead) {
        needsRead = false
        const startedAt = drawCount
        if (!(await readOnce($))) {
          return
        }
        readFrom = startedAt
        await walkBack($)
      }
    } catch {
      // The next drawing asks again.
    } finally {
      reading = null
      schedulePosition($)
    }
  })()
}

// Every stop, oldest first, with its place.
function stopsInOrder(): Stop[] {
  const stops: Stop[] = []
  for (const id of history) {
    if (isStop(id)) {
      stops.push({ id, place: HISTORY_BASE + (fileOrder.get(id) ?? 0) })
    }
  }
  stops.sort((a, b) => a.place - b.place)
  for (const [i, id] of rows.entries()) {
    if (isStop(id)) {
      stops.push({ id, place: i })
    }
  }
  // Rows drawn since the last read began are the newest; they wait for the
  // next read.
  const fresh: string[] = []
  for (const id of drawn.keys()) {
    if (!rowPos.has(id) && !drawnBack.has(id) && isStop(id) && (drawnAt.get(id) ?? 0) >= readFrom) {
      fresh.push(id)
    }
  }
  fresh.sort((a, b) => (drawnAt.get(a) ?? 0) - (drawnAt.get(b) ?? 0))
  for (const [i, id] of fresh.entries()) {
    stops.push({ id, place: rows.length + i })
  }
  return stops
}

function placeOf(id: string, stops: Stop[]): number | undefined {
  const row = rowPos.get(id)
  if (row !== undefined) {
    return row
  }
  const holder = toolRow.get(id)
  if (holder !== undefined) {
    return rowPos.get(holder)
  }
  const order = history.has(id) ? fileOrder.get(id) : fileTool.get(id)
  if (order !== undefined && order < historyEnd) {
    return HISTORY_BASE + order
  }
  return stops.find(stop => stop.id === id)?.place
}

// The row at the top of the view. Claude reports a row's spot when it is
// drawn and when a scroll moves the view's edges across it, so a row the
// view left in one step can keep a spot that says it is in view. Only the
// row at the top edge can have its start above the view, and it is reported
// again whenever the view moves, so the newest such report is the top edge,
// unless a newer report shows a row above it: then that row is the top.
function topOfView(stops: Stop[]): Seen | null {
  const seen: Seen[] = []
  for (const id of visible) {
    const spot = spots.get(id)
    const place = placeOf(id, stops)
    if (spot !== undefined && spot !== null && place !== undefined) {
      seen.push({ id, place, spot, seq: spotSeq.get(id) ?? 0 })
    }
  }
  let edge: Seen | null = null
  for (const row of seen) {
    if (row.spot.first > 0 && (edge === null || row.seq > edge.seq)) {
      edge = row
    }
  }
  if (edge === null && !isScrolledBack) {
    // At the bottom, rows the view left in one step while it followed new
    // output can still say they are in view; the caller scans instead.
    return null
  }
  let top: Seen | null = null
  for (const row of seen) {
    const counts =
      edge === null || row.place >= edge.place || row.seq > edge.seq
    if (counts && (top === null || row.place < top.place)) {
      top = row
    }
  }
  return top
}

// The place of the row the last jump put at the top, while the view has not
// moved since; else undefined. The row may have turned out not to be a stop.
// Rows mounting above it can report it out of view for a moment, or not yet
// at its new place: shortly after the jump that still counts as in place.
function cursorPlace(stops: Stop[]): number | undefined {
  if (cursor === null) {
    return undefined
  }
  const now = spots.get(cursor)
  if (now === undefined || now === null) {
    return Date.now() - cursorAt < SETTLE_MS ? placeOf(cursor, stops) : undefined
  }
  if (now.first !== 0) {
    return undefined
  }
  if (cursorSpot !== null && now.last !== cursorSpot.last) {
    return undefined
  }
  return placeOf(cursor, stops)
}

// The stop before or after `place`; with `isInside`, the stop at `place`
// counts as before it (the view is inside that stop). An index in `stops`;
// `stops.length` past the last; -1 before the first.
function neighbor(stops: Stop[], place: number, dir: -1 | 1, isInside: boolean): number {
  if (dir < 0) {
    for (let i = stops.length - 1; i >= 0; i--) {
      const stop = stops[i]
      if (stop !== undefined && (stop.place < place || (isInside && stop.place === place))) {
        return i
      }
    }
    return -1
  }
  const after = stops.findIndex(stop => stop.place > place)
  return after < 0 ? stops.length : after
}

// The stop to jump to: an index in `stops`; `stops.length` for the bottom;
// -1 for nowhere.
function pickTarget(stops: Stop[], dir: -1 | 1): number {
  const going = flying === null ? undefined : placeOf(flying, stops)
  if (going !== undefined) {
    return neighbor(stops, going, dir, false)
  }
  if (!isScrolledBack && dir > 0) {
    // At the bottom every stop below the top of the view is in view already.
    return isJumping ? stops.length : -1
  }
  const from = cursorPlace(stops)
  if (from !== undefined) {
    return neighbor(stops, from, dir, false)
  }
  const top = topOfView(stops)
  if (top !== null) {
    return neighbor(stops, top.place, dir, top.spot.first > 0)
  }
  // No row Claude reported is in view: rows mounting above the stop the last
  // jump went to can push every known row out for a moment. Go on from that
  // stop.
  const last = cursor === null ? undefined : placeOf(cursor, stops)
  if (last !== undefined) {
    return neighbor(stops, last, dir, false)
  }
  if (!isScrolledBack) {
    // At the bottom with no row cut at the top edge: the last stop whose start
    // is out of view.
    for (let i = stops.length - 1; i >= 0; i--) {
      const id = stops[i]?.id
      const spot = id === undefined ? undefined : spots.get(id)
      if (spot === undefined || spot === null || spot.first > 0) {
        return i
      }
    }
    return -1
  }
  return dir < 0 ? stops.length - 1 : -1
}

// A jump to a row the transcript's text called a stop that Claude then drew
// as no message: not a stop.
function refuteCursor() {
  if (cursor !== null && !drawn.has(cursor) && Date.now() - cursorAt > 150) {
    drawn.set(cursor, 'other')
    cursor = null
  }
}

function schedulePosition($: $) {
  if (positionTimer) {
    return
  }
  positionTimer = true
  $.clock.after(120, async () => {
    positionTimer = false
    const stops = stopsInOrder()
    let at = 0
    if (isScrolledBack) {
      // The stop at the top, or the last one above the tool calls there.
      const place = cursorPlace(stops) ?? topOfView(stops)?.place
      at = place === undefined ? 0 : stops.filter(stop => stop.place <= place).length
    }
    const next: JumpPosition = { at, of: stops.length, isJumping }
    const now = await read($, position)
    if (now.at !== next.at || now.of !== next.of || now.isJumping !== next.isJumping) {
      await update($, position, () => next)
    }
  })
}

// Moves the view to the stop before or after the one at its top.
async function jump($: $, dir: -1 | 1): Promise<Outcome> {
  const startedAt = Date.now()
  refuteCursor()
  const stops = stopsInOrder()
  let index = pickTarget(stops, dir)
  if (debugPath) {
    const top = topOfView(stops)
    const seen = [...visible].map(id => `${id.slice(0, 8)}@${placeOf(id, stops)}:${JSON.stringify(spots.get(id))}#${spotSeq.get(id)}`)
    debug($, `pick ${index}/${stops.length} flying=${flying?.slice(0, 8)} cursor=${cursor?.slice(0, 8)}@${cursorPlace(stops)} top=${top?.id.slice(0, 8)}@${top?.place} visible=${seen.join(' ')}`)
  }
  const ticket = ++jumps
  try {
    for (let tries = 0; tries < MAX_TRIES && index >= 0 && index < stops.length; tries++) {
      const id = stops[index]?.id
      if (id === undefined) {
        return 'none'
      }
      flying = id
      let moved: { deny?: string }
      try {
        moved = await $.ui.scroll({ to: { requestId: id }, block: 'start' })
      } catch (error) {
        debug($, `jump failed: ${String(error)}`)
        return 'none'
      }
      debug($, `jump ${dir} -> ${index + 1}/${stops.length} ${id.slice(0, 8)} ${moved.deny ?? 'ok'} ${Date.now() - startedAt}ms`)
      if (moved.deny === undefined) {
        // A report of the bottom from before this move no longer counts.
        flips += 1
        if (ticket === jumps) {
          cursor = id
          // Claude reports the stop's rows once it is drawn at its new place.
          cursorSpot = null
          cursorAt = Date.now()
        }
        schedulePosition($)
        return 'moved'
      }
      if (moved.deny !== NOT_DRAWN) {
        return moved.deny === NOT_SCROLLABLE ? 'unscrollable' : 'none'
      }
      // Nothing drawn for it (a row Claude hides): not a stop.
      dropped.add(id)
      stops.splice(index, 1)
      if (dir < 0) {
        index -= 1
      }
    }
    return dir > 0 && index >= stops.length ? 'bottom' : 'none'
  } finally {
    if (ticket === jumps) {
      flying = null
    }
  }
}

function noteSpot($: $, id: string, spot: Spot | null | undefined) {
  if (spot === undefined) {
    return
  }
  hasViewport = true
  const before = spots.get(id)
  const isSame =
    before !== undefined &&
    (before === null || spot === null
      ? before === spot
      : before.first === spot.first && before.last === spot.last && before.of === spot.of)
  if (isSame) {
    return
  }
  spots.set(id, spot)
  spotSeq.set(id, ++seq)
  if (spot === null) {
    visible.delete(id)
  } else {
    visible.add(id)
  }
  if (id === cursor && cursorSpot === null && spot !== null && spot.first === 0) {
    // The first report after the jump: the stop at the top of the view.
    cursorSpot = spot
  }
  schedulePosition($)
}

function noteMessage($: $, id: string, kind: Kind, spot: Spot | null | undefined) {
  if (id === 'placeholder') {
    return
  }
  const isNew = !drawn.has(id)
  drawn.set(id, kind)
  if (isNew) {
    drawnAt.set(id, drawCount++)
    if (!rowPos.has(id)) {
      if (isScrolledBack || Date.now() - backAt < 500) {
        drawnBack.add(id)
      }
      requestRead($)
    }
    if (kind !== 'other') {
      schedulePosition($)
    }
  }
  noteSpot($, id, spot)
}

function setJumping($: $, value: boolean) {
  if (isJumping !== value) {
    isJumping = value
    schedulePosition($)
  }
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    debugPath = (await $.env.get('CLAUDE_JUMP_DEBUG_LOG')) ?? null
    if (debugPath === null) {
      debugLines.length = 0
    } else {
      debug($, 'session start')
    }
    return next(e)
  })

  // A resume, /clear, a branch or a rewind swaps the conversation: its rows
  // are drawn again.
  on('session.load', async ($, e, next) => {
    const loaded = await next(e)
    debug($, 'conversation swapped')
    forget()
    requestRead($)
    return loaded
  })

  // The last block of a turn may be drawn before it is stored.
  on('turn.complete', async ($, e, next) => {
    const completed = await next(e)
    if (e.agentId === undefined) {
      requestRead($)
    }
    return completed
  })

  on('ui.render', { component: 'AssistantMessage' }, async ($, e, next) => {
    noteMessage($, e.requestId, 'reply', e.props.onScreen)
    const drawnTree = await next(e)
    const { Box } = $.ui.resolve(e)
    return (
      <Box flexDirection="column" borderStyle="quote" borderColor={REPLY_BAR}>
        {drawnTree}
      </Box>
    )
  })

  on('ui.render', { component: 'UserMessage' }, async ($, e, next) => {
    const isPerson = isPersonPrompt(e.props.origin, e.props.text, e.props.from !== undefined)
    noteMessage($, e.requestId, isPerson ? 'prompt' : 'other', e.props.onScreen)
    if (!isPerson) {
      return next(e)
    }
    const drawnTree = await next(e)
    const { Box } = $.ui.resolve(e)
    return (
      <Box flexDirection="column" borderStyle="quote" borderColor={PROMPT_BAR}>
        {drawnTree}
      </Box>
    )
  })

  // Tool rows are never stops, but where they sit tells where the view is
  // when no stop is in it.
  on('ui.render', { component: 'ToolUse' }, async ($, e, next) => {
    noteSpot($, e.requestId, e.props.onScreen)
    return next(e)
  })

  on('ui.render', { component: 'ToolGroup' }, async ($, e, next) => {
    const first = e.props.calls[0]?.tool_use_id
    if (first !== undefined) {
      noteSpot($, first, e.props.onScreen)
    }
    return next(e)
  })

  on('ui.key', { component: 'Prompt' }, async ($, e, next) => {
    const isArrow = e.key === 'up' || e.key === 'down'
    const dir = e.key === 'up' ? -1 : 1
    const isOption = e.meta === true && e.ctrl === undefined && e.shift === undefined
    const isPlain = e.meta === undefined && e.ctrl === undefined && e.shift === undefined
    if (isArrow && (isOption || (isPlain && isJumping))) {
      if (!hasViewport) {
        // Claude's classic view has no transcript to move.
        return next(e)
      }
      const outcome = await jump($, dir)
      if (outcome === 'moved') {
        setJumping($, true)
        return {}
      }
      if (outcome === 'bottom') {
        cursor = null
        cursorSpot = null
        setJumping($, false)
        return next({ ...e, action: 'scroll:bottom' })
      }
      if (outcome === 'unscrollable') {
        hasViewport = false
        return next(e)
      }
      if (!isScrolledBack && dir > 0) {
        // At the bottom already: the key does what it does without the plugin.
        return next(e)
      }
      return {}
    }
    if (!isJumping) {
      return next(e)
    }
    setJumping($, false)
    if (e.key === 'escape') {
      // Ends the jumping alone: an Esc passed on would stop a running turn.
      return {}
    }
    return next(e)
  })

  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    const isAgent = e.props.view.agentId !== undefined
    if (isAgent !== isAgentView) {
      isAgentView = isAgent
      cursor = null
      cursorSpot = null
      setJumping($, false)
    }
    const isBack = e.props.view.isScrolledBack === true && !isAgent
    if (isBack || isScrolledBack) {
      backAt = Date.now()
    }
    if (isBack !== isScrolledBack) {
      isScrolledBack = isBack
      const flip = ++flips
      if (!isBack) {
        // Back at the bottom, if it stays there: the jumping ends.
        $.clock.after(250, () => {
          // A jump that ends at the bottom keeps the jumping: the stop it went to
          // still starts in view.
          if (flip === flips && !isScrolledBack && cursorPlace(stopsInOrder()) === undefined) {
            cursor = null
            cursorSpot = null
            setJumping($, false)
          }
        })
      }
      schedulePosition($)
    }
    if (!isBack || e.props.hasSurvey) {
      return next(e)
    }
    const shown = await read($, position)
    const { Box, Button, Text } = $.ui.resolve(e)
    const where = shown.of === 0 ? '' : `${shown.at === 0 ? '–' : shown.at} / ${shown.of}`
    return (
      <Box flexDirection="row" justifyContent="flex-end" gap={1}>
        {shown.isJumping && <Text dimColor>↑ ↓ jump · Esc to type</Text>}
        <Button key="jump-up" label="↑" plain onPress={() => jump($, -1)} />
        <Button key="jump-down" label="↓" plain onPress={() => jump($, 1)} />
        {where !== '' && <Text dimColor>{where}</Text>}
      </Box>
    )
  })
}
