import type { Elements, EngineInterface, Register, RenderElement } from 'claude-code'

// Small pictures, four rows tall, of the images Claude reads (under its "Read N files"
// line) and of the image files a reply names. Claude Code draws them with the terminal's
// kitty graphics: WarpOss shows them, setting CLAUDE_CODE_FORCE_TERMINAL_IMAGES=1 for its
// tabs, and so do kitty and Ghostty. In any other terminal this plugin draws nothing.
//
// Claude Code draws only PNG files. A PNG that is small enough is drawn from the file
// itself; any other picture (a big screenshot, a JPEG, HEIC, ...) from a PNG copy at most
// 1024 pixels a side in the plugin's data folder. On macOS the copy is made by ImageIO, which
// turns phone photos upright (sips keeps their pixels as stored, with the turn only noted in
// the metadata that terminals ignore); sips is the fallback. Beside each copy,
// `<copy>.source` holds the path of the file it was made from, so WarpOss's preview card
// shows and opens the original.

type $ = EngineInterface

// A file found under a path Claude read or named.
type Found = { path: string; name: string; key: string; size: number; mtimeMs: number }
type Thumb = { file: string; generation?: number; width: number; height: number; name: string }
type Prep = { kind: 'ready'; thumb: Thumb } | { kind: 'pending' } | { kind: 'failed' }
type Lookup = { at: number; found: Found | undefined }

const ROWS = 4
// The most pictures under one line or reply; the rest are counted.
const MAX_SHOWN = 6
const IMAGE = /\.(png|jpe?g|gif|webp|heic|heif|tiff?|bmp)$/i
const PNG = /\.png$/i
// A PNG up to this size is drawn from the file itself, not from a copy.
const DIRECT_MAX_BYTES = 1_500_000
const DIRECT_MAX_SIDE = 2048
const COPY_SIDE = 1024
const COPY_FOLDER = 'thumbs'
const COPY_DAYS = 14
// How long a look-up of a path a reply names is reused while the reply streams in.
const LOOKUP_MS = 3_000
// Cell height over width when the terminal does not say.
const CELL_RATIO = 2.1

const preps = new Map<string, Prep>()
const lookups = new Map<string, Lookup>()
// Images that were drawn under a "Read N files" line: a reply naming one again shows no
// second copy.
const shownAsRead = new Set<string>()
let canDraw: Promise<boolean> | undefined
let copyFolder: Promise<string | undefined> | undefined
let home: Promise<string | undefined> | undefined
let platform: Promise<string | undefined> | undefined

// Whether this terminal shows Claude Code's pictures.
function drawsHere($: $): Promise<boolean> {
  canDraw ??= (async () => {
    const forced = await $.env.get('CLAUDE_CODE_FORCE_TERMINAL_IMAGES')
    const term = await $.env.get('TERM')
    const program = await $.env.get('TERM_PROGRAM')
    return forced === '1' || term === 'xterm-kitty' || term === 'xterm-ghostty' || program === 'ghostty'
  })()
  return canDraw
}

function dataFolder($: $): Promise<string | undefined> {
  copyFolder ??= $.process
    .hookEnv()
    .then(env => (env.CLAUDE_PLUGIN_DATA ? `${env.CLAUDE_PLUGIN_DATA}/${COPY_FOLDER}` : undefined))
    .catch(() => undefined)
  return copyFolder
}

function homeFolder($: $): Promise<string | undefined> {
  home ??= $.env.get('HOME').catch(() => undefined)
  return home
}

function hostPlatform($: $): Promise<string | undefined> {
  platform ??= $.session
    .info()
    .then(info => info.platform)
    .catch(() => undefined)
  return platform
}

function fileName(path: string): string {
  return path.slice(path.lastIndexOf('/') + 1)
}

// FNV-1a, twice with different seeds: a short file name for a copy.
function hashOf(text: string): string {
  let a = 0x811c9dc5
  let b = 0x01000193 ^ 0x5bd1e995
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i)
    a = Math.imul(a ^ c, 0x01000193) >>> 0
    b = Math.imul(b ^ c, 0x5bd1e995) >>> 0
  }
  return a.toString(16).padStart(8, '0') + b.toString(16).padStart(8, '0')
}

const BASE64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'

// Standard padded base64, as `$.fs.read` answers bytes.
function fromBase64(base64: string): Uint8Array {
  const clean = base64.replace(/=+$/, '')
  const bytes = new Uint8Array(Math.floor((clean.length * 3) / 4))
  let bits = 0
  let held = 0
  let at = 0
  for (const char of clean) {
    const value = BASE64.indexOf(char)
    if (value < 0) continue
    held = (held << 6) | value
    bits += 6
    if (bits >= 8) {
      bits -= 8
      bytes[at++] = (held >> bits) & 0xff
    }
  }
  return bytes.subarray(0, at)
}

// The width and height a PNG file states, or undefined when it is no PNG.
async function pngSize($: $, path: string): Promise<{ width: number; height: number } | undefined> {
  const { base64 } = await $.fs.read(path, { as: 'bytes', offset: 0, length: 24 })
  const bytes = fromBase64(base64)
  const signature = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]
  if (bytes.length < 24 || signature.some((byte, i) => bytes[i] !== byte)) return undefined
  const word = (at: number) =>
    ((bytes[at] ?? 0) * 2 ** 24) + ((bytes[at + 1] ?? 0) << 16) + ((bytes[at + 2] ?? 0) << 8) + (bytes[at + 3] ?? 0)
  const width = word(16)
  const height = word(20)
  return width > 0 && height > 0 ? { width, height } : undefined
}

// The pixel size of any picture, as the platform's converter reads it.
async function pictureSize($: $, path: string, os: string | undefined) {
  if (os === 'macos') {
    const ran = await $.process.run(['/usr/bin/sips', '-g', 'pixelWidth', '-g', 'pixelHeight', path])
    const width = Number(/pixelWidth:\s*(\d+)/.exec(ran.stdout)?.[1])
    const height = Number(/pixelHeight:\s*(\d+)/.exec(ran.stdout)?.[1])
    return ran.exitCode === 0 && width > 0 && height > 0 ? { width, height } : undefined
  }
  const ran = await $.process.run(['identify', '-format', '%w %h', `${path}[0]`])
  const [width = 0, height = 0] = ran.stdout.trim().split(/\s+/).map(Number)
  return ran.exitCode === 0 && width > 0 && height > 0 ? { width, height } : undefined
}

// A JavaScript for Automation script (run by osascript, which comes with macOS) that writes
// an upright PNG copy of a picture: ImageIO's thumbnail with the photo's orientation applied,
// at most `side` pixels a side, saved with no metadata. Arguments: picture, copy, side.
export const UPRIGHT_COPY = `ObjC.import('Foundation'); ObjC.import('ImageIO');
function run(argv) {
  var url = function (path) { return $.NSURL.fileURLWithPath(path) };
  var source = $.CGImageSourceCreateWithURL(url(argv[0]), null);
  if (!source) throw new Error('unreadable picture');
  var options = $.NSMutableDictionary.alloc.init;
  options.setObjectForKey($.NSNumber.numberWithBool(true), $('kCGImageSourceCreateThumbnailFromImageAlways'));
  options.setObjectForKey($.NSNumber.numberWithBool(true), $('kCGImageSourceCreateThumbnailWithTransform'));
  options.setObjectForKey($.NSNumber.numberWithInt(Number(argv[2])), $('kCGImageSourceThumbnailMaxPixelSize'));
  var image = $.CGImageSourceCreateThumbnailAtIndex(source, 0, options);
  if (!image) throw new Error('no picture made');
  var copy = $.CGImageDestinationCreateWithURL(url(argv[1]), $('public.png'), 1, null);
  if (!copy) throw new Error('cannot write the copy');
  $.CGImageDestinationAddImage(copy, image, null);
  if (!$.CGImageDestinationFinalize(copy)) throw new Error('cannot finish the copy');
  return 'ok';
}`

// Writes a PNG copy of `path`, at most COPY_SIDE pixels a side, to `copy`.
async function convert($: $, path: string, copy: string, os: string | undefined): Promise<boolean> {
  const size = await pictureSize($, path, os)
  if (size === undefined) return false
  const longest = Math.max(size.width, size.height)
  if (os === 'macos') {
    const side = String(Math.min(longest, COPY_SIDE))
    const upright = await $.process
      .run(['/usr/bin/osascript', '-l', 'JavaScript', '-e', UPRIGHT_COPY, path, copy, side], { timeoutMs: 30_000 })
      .catch(() => undefined)
    if (upright?.exitCode === 0 && (await pngSize($, copy).catch(() => undefined)) !== undefined) return true
    await $.fs.remove(copy).catch(() => undefined)
  }
  const argv =
    os === 'macos'
      ? ['/usr/bin/sips', '-s', 'format', 'png', ...(longest > COPY_SIDE ? ['-Z', String(COPY_SIDE)] : []), path, '--out', copy]
      : ['convert', `${path}[0]`, '-auto-orient', '-thumbnail', `${COPY_SIDE}x${COPY_SIDE}>`, `png:${copy}`]
  const ran = await $.process.run(argv, { timeoutMs: 30_000 })
  return ran.exitCode === 0
}

// Finds what a thumbnail of `found` is drawn from, making a copy when one is needed.
async function prepare($: $, found: Found): Promise<Prep> {
  if (PNG.test(found.path) && found.size <= DIRECT_MAX_BYTES) {
    const size = await pngSize($, found.path).catch(() => undefined)
    if (size !== undefined && Math.max(size.width, size.height) <= DIRECT_MAX_SIDE) {
      const generation = Math.floor(found.mtimeMs)
      return { kind: 'ready', thumb: { file: found.path, generation, ...size, name: found.name } }
    }
  }
  const folder = await dataFolder($)
  if (folder === undefined) return { kind: 'failed' }
  const copy = `${folder}/${hashOf(found.key)}.png`
  const note = `${copy}.source`
  const made = await pngSize($, copy).catch(() => undefined)
  if (made !== undefined && (await $.fs.exists(note))) {
    return { kind: 'ready', thumb: { file: copy, ...made, name: found.name } }
  }
  // The note first: it also makes the folder the converter writes into.
  await $.fs.write(note, found.path)
  const os = await hostPlatform($)
  const converted = await convert($, found.path, copy, os).catch(() => false)
  const size = converted ? await pngSize($, copy).catch(() => undefined) : undefined
  if (size === undefined) {
    await $.fs.remove(note).catch(() => undefined)
    await $.fs.remove(copy).catch(() => undefined)
    return { kind: 'failed' }
  }
  return { kind: 'ready', thumb: { file: copy, ...size, name: found.name } }
}

// What to draw for `found` now: a thumbnail, room for one being made, or nothing.
function thumbFor($: $, found: Found): Prep {
  const known = preps.get(found.key)
  if (known !== undefined) return known
  preps.set(found.key, { kind: 'pending' })
  void prepare($, found)
    .catch((): Prep => ({ kind: 'failed' }))
    .then(prep => {
      preps.set(found.key, prep)
      $.ui.invalidate('ui.render')
    })
  return { kind: 'pending' }
}

// The image file at `raw`, a path as Claude wrote it.
async function lookUp($: $, raw: string): Promise<Found | undefined> {
  let path = raw.trim()
  if (path.startsWith('file://')) {
    path = path.slice('file://'.length)
    try {
      path = decodeURIComponent(path)
    } catch {
      return undefined
    }
  }
  if (path.startsWith('~/')) {
    const folder = await homeFolder($)
    if (folder === undefined) return undefined
    path = `${folder}${path.slice(1)}`
  }
  if (!IMAGE.test(path)) return undefined
  const stat = await $.fs.stat(path, { resolve: true }).catch(() => undefined)
  const real = stat?.realPath
  if (stat === undefined || real === undefined || stat.kind !== 'file' || !IMAGE.test(real)) return undefined
  return {
    path: real,
    name: fileName(real),
    key: `${real}|${stat.mtimeMs}|${stat.size}`,
    size: stat.size,
    mtimeMs: stat.mtimeMs,
  }
}

// lookUp, reused for a moment: a streaming reply draws again and again.
async function lookUpSoon($: $, raw: string): Promise<Found | undefined> {
  const now = Date.now()
  const known = lookups.get(raw)
  if (known !== undefined && now - known.at < LOOKUP_MS) return known.found
  const found = await lookUp($, raw)
  if (lookups.size > 500) lookups.clear()
  lookups.set(raw, { at: now, found })
  return found
}

// The paths of image files a reply's markdown names: in backticks (spaces allowed), as a
// link's target, or as a plain word.
export function namedImagePaths(text: string): string[] {
  const named: string[] = []
  const add = (path: string | undefined) => {
    const trimmed = path?.trim()
    if (trimmed && IMAGE.test(trimmed) && !named.includes(trimmed)) named.push(trimmed)
  }
  for (const match of text.matchAll(/`([^`\n]+)`/g)) add(match[1])
  for (const match of text.matchAll(/\]\(<?([^)\s>]+)>?\)/g)) add(match[1])
  const word =
    /(?:^|[\s"'(<[])((?:file:\/\/|~\/|\.{1,2}\/|\/)?[^\s"'`()<>[\]]*\.(?:png|jpe?g|gif|webp|heic|heif|tiff?|bmp))(?=$|[\s"'`)\]>,;:!?]|\.(?:\s|$))/gim
  // Words inside backticks and link targets were taken whole above.
  const rest = text.replace(/`[^`\n]+`/g, ' ').replace(/\]\(<?[^)\s>]+>?\)/g, ' ')
  for (const match of rest.matchAll(word)) add(match[1])
  return named
}

// The width in cells of a picture `ROWS` tall, in proportion.
async function columnsFor($: $, thumb: Thumb, room: number): Promise<number> {
  const cell = await $.state
    .get({ plugin: 'engine', key: 'cellPixels' })
    .then(read => read.value)
    .catch(() => undefined)
  const ratio = cell !== undefined && cell.width > 0 && cell.height > 0 ? cell.height / cell.width : CELL_RATIO
  const columns = Math.round((ROWS * ratio * thumb.width) / thumb.height)
  return Math.max(1, Math.min(columns, room, 60))
}

type Terminal = Elements['terminal']

// The pictures of `found` in a row under a line or reply, `room` cells wide; undefined
// while there is nothing to show.
async function pictures($: $, ui: Terminal, found: Found[], room: number): Promise<RenderElement | undefined> {
  const { Box, Image, Text } = ui
  const shown = found.slice(0, MAX_SHOWN)
  const cells: RenderElement[] = []
  for (const each of shown) {
    const prep = thumbFor($, each)
    if (prep.kind === 'failed') continue
    if (prep.kind === 'pending') {
      // Room for the picture being made, so the transcript does not jump when it lands.
      cells.push(<Box key={each.key} height={ROWS} width={ROWS * 2} />)
      continue
    }
    const { thumb } = prep
    const columns = await columnsFor($, thumb, room)
    const source =
      thumb.generation === undefined
        ? ({ file: thumb.file, format: 'png' } as const)
        : ({ file: thumb.file, format: 'png', generation: thumb.generation } as const)
    cells.push(<Image key={each.key} source={source} columns={columns} rows={ROWS} alt={`[image ${thumb.name}]`} />)
  }
  if (cells.length === 0) return undefined
  const more = found.length - shown.length
  return (
    <Box flexDirection="row" flexWrap="wrap" columnGap={1} rowGap={0} marginLeft={2}>
      {cells}
      {more > 0 ? <Text dimColor>{`+${more} more`}</Text> : null}
    </Box>
  )
}

function readPath(input: unknown): string | undefined {
  if (typeof input !== 'object' || input === null) return undefined
  const path = (input as { file_path?: unknown }).file_path
  return typeof path === 'string' && IMAGE.test(path) ? path : undefined
}

async function readImages($: $, inputs: readonly unknown[]): Promise<Found[]> {
  const found: Found[] = []
  for (const input of inputs) {
    const path = readPath(input)
    const image = path === undefined ? undefined : await lookUpSoon($, path)
    if (image !== undefined && !found.some(each => each.path === image.path)) {
      found.push(image)
      shownAsRead.add(image.path)
    }
  }
  return found
}

function cleanOldCopies($: $) {
  void (async () => {
    const folder = await dataFolder($)
    if (folder === undefined || !(await $.fs.exists(folder))) return
    const oldest = Date.now() - COPY_DAYS * 24 * 60 * 60 * 1000
    for (const entry of await $.fs.list(folder)) {
      if (entry.kind === 'file' && entry.mtimeMs < oldest) {
        await $.fs.remove(`${folder}/${entry.name}`).catch(() => undefined)
      }
    }
  })().catch(() => undefined)
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    cleanOldCopies($)
    return started
  })

  // Under a folded run of tool calls ("Read 2 files"): the images it read.
  on('ui.render', { component: 'ToolGroup', surface: 'terminal' }, async ($, e, next) => {
    const row = await next(e)
    if (e.props.isExpanded || !(await drawsHere($))) return row
    const reads = e.props.calls.filter(call => call.tool === 'Read' && !call.isRunning && !call.isErrored)
    const found = await readImages(
      $,
      reads.map(call => call.input),
    )
    const shown = await pictures($, $.ui.resolve(e), found, (e.viewport?.columns ?? 80) - 2)
    if (shown === undefined) return row
    const { Box } = $.ui.resolve(e)
    return (
      <Box flexDirection="column">
        {row}
        {shown}
      </Box>
    )
  })

  // A Read drawn as its own row: in Claude's full transcript (ctrl+o), or unfolded.
  on('ui.render', { component: 'ToolUse', surface: 'terminal' }, async ($, e, next) => {
    const row = await next(e)
    if (e.props.tool !== 'Read' || e.props.isRunning || e.props.isErrored || !(await drawsHere($))) return row
    const found = await readImages($, [e.props.input])
    const shown = await pictures($, $.ui.resolve(e), found, (e.viewport?.columns ?? 80) - 2)
    if (shown === undefined) return row
    const { Box } = $.ui.resolve(e)
    return (
      <Box flexDirection="column">
        {row}
        {shown}
      </Box>
    )
  })

  // Under a reply: the image files it names, but not ones already shown as read.
  on('ui.render', { component: 'AssistantMessage', surface: 'terminal' }, async ($, e, next) => {
    const row = await next(e)
    if (!(await drawsHere($))) return row
    const found: Found[] = []
    for (const path of namedImagePaths(e.props.text)) {
      const image = await lookUpSoon($, path)
      if (image !== undefined && !shownAsRead.has(image.path) && !found.some(each => each.path === image.path)) {
        found.push(image)
      }
    }
    const shown = await pictures($, $.ui.resolve(e), found, (e.viewport?.columns ?? 80) - 2)
    if (shown === undefined) return row
    const { Box } = $.ui.resolve(e)
    return (
      <Box flexDirection="column">
        {row}
        {shown}
      </Box>
    )
  })
}
