import { expect, test } from 'claude-code/testing'
import type { On } from 'claude-code'

import { namedImagePaths, UPRIGHT_COPY } from '../hooks/register'

// The first 24 bytes of PNG files of these sizes, base64: all the plugin reads of a PNG.
const PNG_1600X1000 = 'iVBORw0KGgoAAAANSUhEUgAABkAAAAPo'
const PNG_1024X640 = 'iVBORw0KGgoAAAANSUhEUgAABAAAAAKA'
const PNG_640X1024 = 'iVBORw0KGgoAAAANSUhEUgAAAoAAAAQA'

type File = { size: number; header?: string }

// Command output that was not cut short.
const WHOLE = { isStdoutTruncated: false, isStderrTruncated: false }

// Stands for the Mac the plugin runs on: its files, environment and commands.
function mac(
  on: On,
  files: Record<string, File>,
  env: Record<string, string> = { CLAUDE_CODE_FORCE_TERMINAL_IMAGES: '1' },
  imageIO: 'works' | 'fails' = 'works',
) {
  const writes: { path: string; text: string }[] = []
  const runs: string[][] = []
  on('env.get', (_, e) => ({ value: env[e.name] }))
  on('session.info', () => ({ value: { platform: 'macos', transcriptPath: '/tmp/session.jsonl' } }))
  on('process.hookEnv', () => ({ value: { CLAUDE_PLUGIN_DATA: '/data/peek' } }))
  on('fs.stat', (_, e) => {
    const file = files[e.path]
    if (file === undefined) throw new Error(`stat ${e.path} failed: ENOENT`)
    return { value: { kind: 'file', size: file.size, mtimeMs: 1000.5, isLink: false, version: 1, realPath: e.path } }
  })
  on('fs.read', (_, e) => {
    const header = files[e.path]?.header
    if (header === undefined) throw new Error(`read ${e.path} failed: ENOENT`)
    return { value: { base64: header } }
  })
  on('fs.exists', (_, e) => ({ value: files[e.path] !== undefined }))
  on('fs.write', (_, e) => {
    writes.push({ path: e.path, text: e.text })
    files[e.path] = { size: e.text.length }
    return { value: undefined }
  })
  on('fs.remove', (_, e) => {
    delete files[e.path]
    return { value: undefined }
  })
  on('process.run', (_, e) => {
    runs.push([...e.argv])
    if (e.argv[0] === '/usr/bin/osascript') {
      const copy = e.argv[6]
      if (imageIO === 'fails' || copy === undefined) return { value: { exitCode: 1, stdout: '', stderr: 'no', ...WHOLE } }
      files[copy] = { size: 700_000, header: PNG_640X1024 }
      return { value: { exitCode: 0, stdout: 'ok\n', stderr: '', ...WHOLE } }
    }
    if (e.argv.includes('-g')) return { value: { exitCode: 0, stdout: 'x\n  pixelWidth: 3024\n  pixelHeight: 1890\n', stderr: '', ...WHOLE } }
    const out = e.argv[e.argv.indexOf('--out') + 1]
    if (out !== undefined) files[out] = { size: 900_000, header: PNG_1024X640 }
    return { value: { exitCode: 0, stdout: '', stderr: '', ...WHOLE } }
  })
  return { writes, runs }
}

function readGroup(...paths: string[]) {
  return {
    plugin: 'peek',
    surface: 'terminal',
    component: 'ToolGroup',
    props: {
      calls: paths.map(file_path => ({
        tool: 'Read',
        input: { file_path },
        isRunning: false,
        isErrored: false,
        isInterrupted: false,
      })),
      isActive: false,
      isExpanded: false,
    },
  } as const
}

function reply(text: string) {
  return {
    plugin: 'peek',
    surface: 'terminal',
    component: 'AssistantMessage',
    props: { text, isFirstOfReply: true },
  } as const
}

test('finds image paths in backticks, links and plain words', () => {
  expect(
    namedImagePaths(
      'Saved `~/Desktop/Screenshot 2026-12-15 at 10.00.00.png` and ![chart](out/chart.png).\n' +
        'The logo is /Users/s/app/logo.JPG, see also file:///tmp/a%20b.webp and notes.md.',
    ),
  ).toEqual([
    '~/Desktop/Screenshot 2026-12-15 at 10.00.00.png',
    'out/chart.png',
    '/Users/s/app/logo.JPG',
    'file:///tmp/a%20b.webp',
  ])
  expect(namedImagePaths('Ends a sentence: shot.png. Not an image: shot.png.bak')).toEqual(['shot.png'])
})

test('a small PNG Claude read is drawn from the file itself, four rows tall and in proportion', async ($, on) => {
  const { runs } = mac(on, { '/shots/chart.png': { size: 400_000, header: PNG_1600X1000 } })
  const ui = await $.ui.mount(readGroup('/shots/chart.png', '/shots/notes.md'))
  await ui.redraw()
  const image = await ui.find({ type: 'Image' })
  expect(image?.props).toMatchObject({
    source: { file: '/shots/chart.png', format: 'png', generation: 1000 },
    rows: 4,
    columns: 13,
  })
  expect(await ui.findAll({ type: 'Image' })).toHaveLength(1)
  expect(await ui.keepsBeneath()).toBe(true)
  expect(runs).toEqual([])
  await ui.unmount()
})

test('a big screenshot is drawn from a smaller copy that names its original', async ($, on) => {
  const { writes, runs } = mac(on, { '/shots/big.png': { size: 6_000_000, header: PNG_1600X1000 } })
  const ui = await $.ui.mount(readGroup('/shots/big.png'))
  await ui.redraw()
  const image = await ui.find({ type: 'Image' })
  const source = image?.props.source as { file: string } | undefined
  expect(source?.file).toMatch(/^\/data\/peek\/thumbs\/[0-9a-f]{16}\.png$/)
  expect(writes).toEqual([{ path: `${source?.file}.source`, text: '/shots/big.png' }])
  expect(runs[1]).toEqual(['/usr/bin/osascript', '-l', 'JavaScript', '-e', UPRIGHT_COPY, '/shots/big.png', source?.file, '1024'])
  // The copy ImageIO wrote is 640 x 1024 (upright), at 2.1 rows a column.
  expect(image?.props.columns).toBe(5)
  await ui.unmount()
})

test('where ImageIO fails, sips makes the copy', async ($, on) => {
  const { runs } = mac(
    on,
    { '/shots/photo.jpg': { size: 3_000_000 } },
    { CLAUDE_CODE_FORCE_TERMINAL_IMAGES: '1' },
    'fails',
  )
  const ui = await $.ui.mount(readGroup('/shots/photo.jpg'))
  await ui.redraw()
  const image = await ui.find({ type: 'Image' })
  const source = image?.props.source as { file: string } | undefined
  expect(runs[1]?.[0]).toBe('/usr/bin/osascript')
  expect(runs[2]).toEqual(['/usr/bin/sips', '-s', 'format', 'png', '-Z', '1024', '/shots/photo.jpg', '--out', source?.file])
  // 1024 x 640 at 2.1 rows a column.
  expect(image?.props.columns).toBe(13)
  await ui.unmount()
})

test('a reply shows the pictures it names, but not one already shown as read', async ($, on) => {
  mac(on, {
    '/shots/chart.png': { size: 400_000, header: PNG_1600X1000 },
    '/shots/new.png': { size: 300_000, header: PNG_1600X1000 },
  })
  const group = await $.ui.mount(readGroup('/shots/chart.png'))
  await group.redraw()
  const ui = await $.ui.mount(reply('I compared `/shots/chart.png` with /shots/new.png and /shots/gone.png.'))
  await ui.redraw()
  const images = await ui.findAll({ type: 'Image' })
  expect(images.map(image => (image.props.source as { file: string }).file)).toEqual(['/shots/new.png'])
  expect(await ui.keepsBeneath()).toBe(true)
  await group.unmount()
  await ui.unmount()
})

test('in a terminal that shows no pictures, nothing is added', async ($, on) => {
  mac(on, { '/shots/chart.png': { size: 400_000, header: PNG_1600X1000 } }, { TERM: 'xterm-256color' })
  const ui = await $.ui.mount(readGroup('/shots/chart.png'))
  await ui.redraw()
  expect(await ui.find({ type: 'Image' })).toBeUndefined()
  expect(await ui.keepsBeneath()).toBe(true)
  await ui.unmount()
})
