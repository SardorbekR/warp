# peek

A Claude Code plugin that shows small pictures, four lines tall, of the images
Claude works with:

- under the `Read N files` line, the images Claude read;
- under a reply, the image files it names (a path in backticks, a link, or a
  plain path), when the file exists. An image already shown under a `Read`
  line is not shown again.

Up to six pictures show in a row; more are counted (`+2 more`).

## Where it shows

Claude Code draws the pictures with the terminal's kitty graphics. WarpOss
shows them: it sets `CLAUDE_CODE_FORCE_TERMINAL_IMAGES=1` for its tabs, and
resting the mouse on a picture there opens a bigger copy. kitty and Ghostty
show them too. In any other terminal (official Warp, Terminal, iTerm2) the
plugin draws nothing, so nothing changes there.

## How pictures are made

Claude Code draws only PNG files. A PNG up to 1.5 MB and 2048 pixels a side is
drawn from the file itself. Any other picture (a bigger screenshot, JPEG, GIF,
WebP, HEIC, TIFF, BMP) is drawn from a PNG copy at most 1024 pixels a side.
On macOS the copy is made with ImageIO (through `osascript`, which comes with
macOS), which turns phone photos upright; `sips` is the fallback, and it keeps
a photo's pixels as stored. On Linux it is ImageMagick's `convert`, when it is
installed. The copies are kept in the plugin's
data folder under `thumbs/` and removed after 14 days. Beside each copy,
`<copy>.source` holds the path of the original, so the bigger copy WarpOss
shows, and its Show in Finder and Open in Preview buttons, are about the
original file.

## Install from a local folder

```sh
claude plugin marketplace add /path/to/claude-mods
claude plugin install peek@sardor-mods
```

New sessions load it on start. A session that was already running loads it
after you type `/reload-plugins` in it, best while Claude is idle.

Remove it with `claude plugin uninstall peek@sardor-mods`.
