//! A Quick Look style card for pictures in the terminal.
//!
//! Resting the mouse on a picture that a program drew with kitty Unicode placeholders (Claude
//! Code's image thumbnails), or on a path to an image file, opens a bigger copy of it next to the
//! picture or path. The card shows only the picture. While the mouse is on the card, the file's
//! name and size and two small buttons (Show in Finder, Open in Preview) appear over it. Pinch to
//! zoom, scroll with two fingers or drag to move around a zoomed picture, double-click to zoom in
//! or back out, and drag the corner grip to resize. The card stays while the mouse is on the
//! picture, the path or the card, and closes shortly after it leaves them, or on Escape.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context as _, anyhow};
use bytes::Bytes;
#[cfg(target_os = "macos")]
use command::blocking::Command;
use warpui::assets::asset_cache::{
    AssetCache, AssetSource, AssetState, AsyncAssetId, AsyncAssetType,
};
use warpui::r#async::{SpawnedFutureHandle, Timer};
use warpui::color::ColorU;
use warpui::elements::{
    AnchorPair, Border, ChildAnchor, Container, CornerRadius, CrossAxisAlignment, DropShadow, Fill,
    Flex, Hoverable, MainAxisAlignment, MainAxisSize, MouseStateHandle, OffsetPositioning,
    OffsetType, ParentAnchor, ParentElement as _, ParentOffsetBounds, Point as UiPoint,
    PositionedElementOffsetBounds, PositioningAxis, Radius, Stack, Text, XAxisAnchor, YAxisAnchor,
    ZIndex,
};
use warpui::event::DispatchedEvent;
use warpui::fonts::{Properties, Weight};
use warpui::geometry::rect::RectF;
use warpui::geometry::vector::{Vector2F, vec2f};
use warpui::image_cache::{
    AnimatedImageBehavior, CacheOption, CustomImageFormat, CustomImageHeader, FitType, Image,
    ImageCache, ImageType, StaticImage,
};
use warpui::platform::Cursor;
use warpui::{
    AfterLayoutContext, AppContext, ClipBounds, Element, Event, EventContext, LayoutContext,
    PaintContext, SingletonEntity as _, SizeConstraint, ViewContext,
};

use super::{GridHighlightedLink, TerminalAction, TerminalView};
use crate::appearance::Appearance;
use crate::terminal::grid_renderer::{
    HOVERED_LINK_FIRST_CELL_POSITION_ID, kitty_image_position_id,
};
use crate::terminal::model::image_map::StoredImageMetadata;
use crate::terminal::model::index::Point;
use crate::terminal::model::terminal_model::WithinModel;

/// How long the mouse rests on a picture or path before its card opens.
const OPEN_DELAY: Duration = Duration::from_millis(400);
/// How long it rests on another picture before the open card switches to it.
const SWITCH_DELAY: Duration = Duration::from_millis(120);
/// How long the card stays after the mouse leaves, so the mouse can move onto the card.
const CLOSE_DELAY: Duration = Duration::from_millis(300);

/// The card's longer side, in points, until it is resized.
const DEFAULT_LONG_SIDE: f32 = 440.;
const MIN_LONG_SIDE: f32 = 160.;
const MAX_LONG_SIDE: f32 = 1600.;
/// The card is never narrower or shorter than this, so the overlays fit on a thin picture.
const MIN_SHORT_SIDE: f32 = 120.;
/// A card that would be smaller than this on either side (no room in the window) is not shown.
const MIN_SHOWN_SIDE: f32 = 48.;
/// Space between the card and the picture or path it belongs to.
const CARD_GAP: f32 = 6.;
/// Space kept between the card and the window's edges.
const WINDOW_MARGIN: f32 = 8.;
const CARD_CORNER_RADIUS: f32 = 12.;
const MAX_ZOOM: f32 = 16.;
/// Points one line of a non-precise scroll wheel moves a zoomed picture.
const SCROLL_LINE_POINTS: f32 = 24.;
const GRIP_SIZE: f32 = 18.;

/// Larger files are not previewed.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// The decoded picture is shrunk to at most this many pixels on its longer side: sharp at any
/// card size, and at most 36 MiB in memory.
const MAX_DECODED_SIDE: u32 = 3072;
/// Pictures larger than this on a side, or needing more memory to decode, are refused.
const MAX_SOURCE_SIDE: u32 = 20_000;
const MAX_DECODE_ALLOC: u64 = 1024 * 1024 * 1024;
/// How many decoded files stay in memory for quick reopening.
const RECENT_PREVIEWS_KEPT: usize = 4;

/// File types the card can show (the formats this app decodes).
const PREVIEWABLE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

// The overlays sit on top of arbitrary pictures, so their colors are fixed (dark, translucent,
// light text) rather than taken from the theme: they must read the same on any picture.
const SCRIM_COLOR: ColorU = ColorU {
    r: 12,
    g: 13,
    b: 18,
    a: 215,
};
const SCRIM_CLEAR: ColorU = ColorU {
    r: 12,
    g: 13,
    b: 18,
    a: 0,
};
const OVERLAY_TEXT: ColorU = ColorU {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};
const OVERLAY_DETAIL_TEXT: ColorU = ColorU {
    r: 212,
    g: 215,
    b: 224,
    a: 255,
};
const PILL_BACKGROUND: ColorU = ColorU {
    r: 30,
    g: 32,
    b: 41,
    a: 209,
};
const PILL_HOVER_BACKGROUND: ColorU = ColorU {
    r: 56,
    g: 59,
    b: 74,
    a: 235,
};
const PILL_BORDER: ColorU = ColorU {
    r: 255,
    g: 255,
    b: 255,
    a: 41,
};
const PILL_TEXT: ColorU = ColorU {
    r: 242,
    g: 243,
    b: 247,
    a: 255,
};
const GRIP_COLOR: ColorU = ColorU {
    r: 227,
    g: 229,
    b: 236,
    a: 230,
};
const CARD_SHADOW: ColorU = ColorU {
    r: 0,
    g: 0,
    b: 0,
    a: 120,
};

thread_local! {
    /// The card's longer side, and whether the user chose it by resizing a card.
    static LONG_SIDE: Cell<(f32, bool)> = const { Cell::new((DEFAULT_LONG_SIDE, false)) };
    /// The decoded files shown most recently, newest first.
    static RECENT_PREVIEW_SOURCES: RefCell<VecDeque<AssetSource>> = const { RefCell::new(VecDeque::new()) };
}

/// The full size of each decoded file, by its asset key. Filled in on the decoding thread.
static ORIGINAL_SIZES: LazyLock<Mutex<HashMap<String, (u32, u32)>>> =
    LazyLock::new(Default::default);

/// Marks the asset ids of decoded preview files.
struct ImagePreviewAsset;
impl AsyncAssetType for ImagePreviewAsset {}

/// Whether `path` names a file type the card can show.
pub(super) fn is_previewable_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            PREVIEWABLE_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Whether some text that may hold a path mentions an image file extension: a cheap check
/// before looking for the file on disk.
pub(super) fn may_name_image_file(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    PREVIEWABLE_EXTENSIONS
        .iter()
        .any(|extension| text.contains(&format!(".{extension}")))
}

/// The local path a `file://` URI points to.
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let url = url::Url::parse(uri).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    // Some programs put the host name in file URIs; the path is what matters here.
    let path = urlencoding::decode(url.path()).ok()?;
    Some(PathBuf::from(path.into_owned()))
}

/// The file a picture was copied from, when a file beside the copy, `<copy>.source`, holds the
/// original's absolute path. The Claude add-on "peek" draws its thumbnails from such copies
/// (smaller PNGs: Claude Code draws only PNG files), so the card can show the original.
fn copied_from(copy: &Path) -> Option<PathBuf> {
    const MAX_NOTE_BYTES: u64 = 4096;
    let mut note = copy.as_os_str().to_owned();
    note.push(".source");
    let note = PathBuf::from(note);
    let metadata = std::fs::metadata(&note).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_NOTE_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(&note).ok()?;
    let original = PathBuf::from(text.trim_end_matches(['\n', '\r']));
    (original.is_absolute() && original != copy && original.is_file()).then_some(original)
}

/// What the mouse is on.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ImagePreviewTarget {
    /// A picture a program drew with kitty placeholders, and the file it came from when the
    /// program sent a path.
    Thumbnail {
        image_id: u32,
        path: Option<PathBuf>,
    },
    /// A path to an image file in the terminal's text.
    FileLink { path: PathBuf },
}

impl ImagePreviewTarget {
    /// The saved position of the picture or path, which the card sits next to.
    fn anchor_position_id(&self) -> String {
        match self {
            Self::Thumbnail { image_id, .. } => kitty_image_position_id(*image_id),
            Self::FileLink { .. } => HOVERED_LINK_FIRST_CELL_POSITION_ID.to_owned(),
        }
    }

    fn file_path(&self) -> Option<&Path> {
        match self {
            Self::Thumbnail { path, .. } => path.as_deref(),
            Self::FileLink { path } => Some(path),
        }
    }
}

/// What the card says about the picture.
#[derive(Clone, Debug, Default)]
struct ImageDetails {
    path: Option<PathBuf>,
    file_bytes: Option<u64>,
    /// The picture's full size in pixels, when known before decoding.
    pixel_size: Option<(u32, u32)>,
    /// Where the decoding thread records the full size.
    size_key: Option<String>,
}

struct OpenImagePreview {
    target: ImagePreviewTarget,
    source: AssetSource,
    details: ImageDetails,
    /// For a path: where its first cell was on screen the last time it was underlined. The
    /// underline, and the position saved with it, go away once the mouse leaves the path for the
    /// card, and the card must stay put.
    link_anchor: Cell<Option<RectF>>,
}

struct PendingImagePreview {
    target: ImagePreviewTarget,
    task: SpawnedFutureHandle,
}

/// Zoom and pan of the open card, and the drag in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CardGesture {
    /// 1 shows the whole picture.
    zoom: f32,
    /// Where the picture's center is, from the card's center, in points.
    offset: Vector2F,
    drag: Option<CardDrag>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CardDrag {
    Pan {
        last: Vector2F,
    },
    Resize {
        start: Vector2F,
        start_size: Vector2F,
    },
}

impl Default for CardGesture {
    fn default() -> Self {
        Self {
            zoom: 1.,
            offset: Vector2F::zero(),
            drag: None,
        }
    }
}

impl CardGesture {
    fn is_zoomed(&self) -> bool {
        self.zoom > 1.001
    }

    /// Zooms by `factor`, keeping the point of the picture under `focus` (from the card's
    /// center) where it is. `card` is the card's size and `fit` the picture's size at zoom 1.
    fn zoom_about(&mut self, factor: f32, focus: Vector2F, card: Vector2F, fit: Vector2F) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let zoom = (self.zoom * factor).clamp(1., MAX_ZOOM);
        let applied = zoom / self.zoom;
        self.offset = focus - (focus - self.offset) * applied;
        self.zoom = zoom;
        self.keep_picture_on_card(card, fit);
    }

    fn pan(&mut self, delta: Vector2F, card: Vector2F, fit: Vector2F) {
        if !self.is_zoomed() || !delta.x().is_finite() || !delta.y().is_finite() {
            return;
        }
        self.offset += delta;
        self.keep_picture_on_card(card, fit);
    }

    /// Back to the whole picture.
    fn reset_zoom(&mut self) {
        self.zoom = 1.;
        self.offset = Vector2F::zero();
    }

    /// No empty space on a side of the card that the picture is big enough to cover.
    fn keep_picture_on_card(&mut self, card: Vector2F, fit: Vector2F) {
        if !self.is_zoomed() {
            self.reset_zoom();
            return;
        }
        let shown = fit * self.zoom;
        let limit = |shown: f32, card: f32| ((shown - card) / 2.).max(0.);
        let (limit_x, limit_y) = (limit(shown.x(), card.x()), limit(shown.y(), card.y()));
        self.offset = vec2f(
            self.offset.x().clamp(-limit_x, limit_x),
            self.offset.y().clamp(-limit_y, limit_y),
        );
    }
}

type CardGestureHandle = Arc<Mutex<CardGesture>>;

/// The image preview card's state, kept by the terminal view.
#[derive(Default)]
pub(super) struct ImagePreviewState {
    /// The last grid position of the mouse, to look again once a path under it is recognized.
    last_position: Option<WithinModel<Point>>,
    /// What the mouse is on now.
    hovered: Option<ImagePreviewTarget>,
    /// Whether the mouse is on the open card.
    card_hovered: bool,
    /// A card waiting for its delay or its picture.
    pending: Option<PendingImagePreview>,
    close_timer: Option<SpawnedFutureHandle>,
    open: Option<OpenImagePreview>,
    card_mouse_state: MouseStateHandle,
    show_in_finder_mouse_state: MouseStateHandle,
    open_in_preview_mouse_state: MouseStateHandle,
    gesture: CardGestureHandle,
}

impl ImagePreviewState {
    fn cancel_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.task.abort();
        }
    }

    fn cancel_close_timer(&mut self) {
        if let Some(timer) = self.close_timer.take() {
            timer.abort();
        }
    }
}

/// Where the card goes and how big it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CardPlacement {
    size: Vector2F,
    /// Above the picture or path, or else below it.
    above: bool,
}

/// The picture's size when fit into `card` keeping its shape.
fn contain_fit(image: Vector2F, card: Vector2F) -> Vector2F {
    if image.x() <= 0. || image.y() <= 0. {
        return Vector2F::zero();
    }
    let scale = (card.x() / image.x()).min(card.y() / image.y());
    image * scale
}

/// Works out the card's size and side. The card has the picture's shape with its longer side at
/// `long_side` (not larger than the picture unless the user resized a card), goes above the
/// anchor if it fits there or there is more room there, and shrinks to fit the window.
fn card_placement(
    anchor: RectF,
    window_size: Vector2F,
    image_size: Vector2F,
    long_side: f32,
    user_sized: bool,
) -> Option<CardPlacement> {
    let values = [
        image_size.x(),
        image_size.y(),
        window_size.x(),
        window_size.y(),
        long_side,
    ];
    if values.iter().any(|value| !value.is_finite()) || image_size.x() <= 0. || image_size.y() <= 0.
    {
        return None;
    }
    let image_long = image_size.x().max(image_size.y());
    let mut long = long_side.clamp(MIN_LONG_SIDE, MAX_LONG_SIDE);
    if !user_sized {
        long = long.min(image_long.max(MIN_LONG_SIDE));
    }
    let shaped = image_size * (long / image_long);
    let size = vec2f(
        shaped.x().max(MIN_SHORT_SIDE),
        shaped.y().max(MIN_SHORT_SIDE),
    );

    let space_above = anchor.min_y() - CARD_GAP - WINDOW_MARGIN;
    let space_below = window_size.y() - anchor.max_y() - CARD_GAP - WINDOW_MARGIN;
    let above = size.y() <= space_above || (size.y() > space_below && space_above >= space_below);
    let max_height = if above { space_above } else { space_below };
    let max_width = window_size.x() - 2. * WINDOW_MARGIN;
    let shrink = (max_width / size.x()).min(max_height / size.y()).min(1.);
    let size = size * shrink;
    if !(size.x() >= MIN_SHOWN_SIDE && size.y() >= MIN_SHOWN_SIDE) {
        return None;
    }
    Some(CardPlacement {
        size: vec2f(size.x().round(), size.y().round()),
        above,
    })
}

/// The new longer side of a card being resized from its corner grip. The grip is on the card's
/// right side, at the top when `grip_at_top`; dragging it away from the card grows the card.
fn resized_long_side(
    start: Vector2F,
    position: Vector2F,
    start_size: Vector2F,
    grip_at_top: bool,
) -> Option<f32> {
    if start_size.x() <= 0. || start_size.y() <= 0. {
        return None;
    }
    let delta = position - start;
    let grow = vec2f(delta.x(), if grip_at_top { -delta.y() } else { delta.y() });
    // The card keeps its shape, so follow the direction the mouse moved most, relative to the
    // card's size.
    let (relative_x, relative_y) = (grow.x() / start_size.x(), grow.y() / start_size.y());
    let scale = 1.
        + if relative_x.abs() >= relative_y.abs() {
            relative_x
        } else {
            relative_y
        };
    let long = start_size.x().max(start_size.y()) * scale;
    long.is_finite()
        .then(|| long.clamp(MIN_LONG_SIDE, MAX_LONG_SIDE))
}

/// "1179 × 2556 · 412 KB", leaving out what is not known.
fn details_text(pixel_size: Option<(u32, u32)>, file_bytes: Option<u64>) -> Option<String> {
    let size = pixel_size.map(|(width, height)| format!("{width} × {height}"));
    let bytes = file_bytes.map(human_bytes);
    match (size, bytes) {
        (Some(size), Some(bytes)) => Some(format!("{size} · {bytes}")),
        (Some(text), None) | (None, Some(text)) => Some(text),
        (None, None) => None,
    }
}

fn human_bytes(bytes: u64) -> String {
    const KB: f64 = 1000.;
    let bytes_f = bytes as f64;
    if bytes_f < KB {
        format!("{bytes} B")
    } else if bytes_f < KB * KB {
        format!("{:.0} KB", bytes_f / KB)
    } else {
        format!("{:.1} MB", bytes_f / (KB * KB))
    }
}

/// Reads and decodes an image file for the card, off the main thread: shrunk to at most
/// [`MAX_DECODED_SIDE`] and passed on as raw pixels, so the main thread only wraps them.
fn decode_preview_file(path: &Path, size_key: &str) -> anyhow::Result<Bytes> {
    use image::ImageDecoder as _;

    let metadata = std::fs::metadata(path).context("reading file metadata")?;
    anyhow::ensure!(metadata.is_file(), "not a regular file");
    anyhow::ensure!(
        metadata.len() <= MAX_FILE_BYTES,
        "file too large to preview"
    );
    let data = std::fs::read(path).context("reading file")?;

    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .context("reading image format")?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().context("reading image")?;
    limits
        .reserve(decoder.total_bytes())
        .context("image too large to preview")?;
    // Photos are often stored sideways, with the way to turn them in their metadata.
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut decoded = image::DynamicImage::from_decoder(decoder).context("decoding image")?;
    decoded.apply_orientation(orientation);

    let (width, height) = (decoded.width(), decoded.height());
    anyhow::ensure!(width > 0 && height > 0, "image has no pixels");
    if let Ok(mut sizes) = ORIGINAL_SIZES.lock() {
        sizes.insert(size_key.to_owned(), (width, height));
    }

    let decoded = if width.max(height) > MAX_DECODED_SIDE {
        decoded.thumbnail(MAX_DECODED_SIDE, MAX_DECODED_SIDE)
    } else {
        decoded
    };
    let rgba = decoded.into_rgba8();
    let (kept_width, kept_height) = rgba.dimensions();
    let bytes = CustomImageHeader::prepend_custom_header(
        rgba.into_raw(),
        kept_width,
        kept_height,
        CustomImageFormat::Rgba,
    )
    .map_err(|err| anyhow!("{err:?}"))?;
    Ok(Bytes::from(bytes))
}

/// The asset for an image file, decoded off the main thread. Its key includes the file's
/// modification time and size, so an edited file is read again.
fn preview_file_source(path: &Path, metadata: &std::fs::Metadata) -> (AssetSource, String) {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos());
    let key = format!("{}|{modified}|{}", path.display(), metadata.len());
    let fetch_path = path.to_path_buf();
    let fetch_key = key.clone();
    let source = AssetSource::Async {
        id: AsyncAssetId::new::<ImagePreviewAsset>(key.clone()),
        fetch: Arc::new(move || {
            let path = fetch_path.clone();
            let size_key = fetch_key.clone();
            Box::pin(async move { decode_preview_file(&path, &size_key) })
        }),
    };
    (source, key)
}

/// The picture a program sent as bytes, as the terminal keeps it.
fn thumbnail_source(image_id: u32) -> AssetSource {
    AssetSource::Raw {
        id: image_id.to_string(),
    }
}

/// Keeps the decoded files of the last few cards in memory and frees older ones.
fn remember_preview_source(source: &AssetSource, app: &AppContext) {
    if !matches!(source, AssetSource::Async { .. }) {
        return;
    }
    let forgotten = RECENT_PREVIEW_SOURCES.with(|recent| {
        let mut recent = recent.borrow_mut();
        recent.retain(|kept| kept != source);
        recent.push_front(source.clone());
        let mut forgotten = Vec::new();
        while recent.len() > RECENT_PREVIEWS_KEPT {
            if let Some(old) = recent.pop_back() {
                forgotten.push(old);
            }
        }
        forgotten
    });
    for old in forgotten {
        AssetCache::as_ref(app).forget_asset::<ImageType>(&old);
        if let AssetSource::Async { id, .. } = &old
            && let Ok(mut sizes) = ORIGINAL_SIZES.lock()
        {
            sizes.remove(id.key());
        }
    }
}

fn long_side() -> (f32, bool) {
    LONG_SIDE.with(Cell::get)
}

impl TerminalView {
    /// Follows the mouse over the grid (`None` when it leaves) to open and close image cards.
    pub(super) fn update_image_preview_hover(
        &mut self,
        position: Option<&WithinModel<Point>>,
        ctx: &mut ViewContext<Self>,
    ) {
        self.image_preview.last_position = position.copied();
        let target = position.and_then(|position| self.image_preview_target_at(position, ctx));
        if target == self.image_preview.hovered {
            return;
        }
        self.image_preview.hovered = target;
        self.reconcile_image_preview(ctx);
    }

    /// Looks again at the last mouse position, after a path under it was recognized.
    pub(super) fn refresh_image_preview_hover(&mut self, ctx: &mut ViewContext<Self>) {
        let position = self.image_preview.last_position;
        self.update_image_preview_hover(position.as_ref(), ctx);
    }

    /// Records whether the mouse is on the card.
    pub(super) fn set_image_preview_card_hovered(
        &mut self,
        hovered: bool,
        ctx: &mut ViewContext<Self>,
    ) {
        if self.image_preview.card_hovered == hovered {
            return;
        }
        self.image_preview.card_hovered = hovered;
        self.reconcile_image_preview(ctx);
    }

    /// Resizes cards from now on.
    pub(super) fn resize_image_preview(&mut self, long_side: f32, ctx: &mut ViewContext<Self>) {
        if !long_side.is_finite() {
            return;
        }
        LONG_SIDE.with(|cell| cell.set((long_side.clamp(MIN_LONG_SIDE, MAX_LONG_SIDE), true)));
        ctx.notify();
    }

    /// Opens an image in Preview (the default app outside macOS).
    pub(super) fn open_image_in_preview(&mut self, path: &Path, ctx: &mut ViewContext<Self>) {
        #[cfg(target_os = "macos")]
        {
            let opened = Command::new("/usr/bin/open")
                .arg("-a")
                .arg("Preview")
                .arg(path)
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .spawn();
            match opened {
                Ok(mut child) => {
                    // Reap the short-lived `open` process off the main thread.
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    return;
                }
                Err(err) => log::warn!("Could not open the image in Preview: {err}"),
            }
        }
        ctx.open_file_path(path);
    }

    /// Closes the card and forgets any card about to open. Returns whether a card was open.
    pub(super) fn dismiss_image_preview(&mut self, ctx: &mut ViewContext<Self>) -> bool {
        self.image_preview.cancel_pending();
        self.image_preview.cancel_close_timer();
        self.hide_image_preview_card(ctx)
    }

    fn hide_image_preview_card(&mut self, ctx: &mut ViewContext<Self>) -> bool {
        let state = &mut self.image_preview;
        let was_open = state.open.take().is_some();
        state.card_hovered = false;
        for mouse_state in [
            &state.card_mouse_state,
            &state.show_in_finder_mouse_state,
            &state.open_in_preview_mouse_state,
        ] {
            if let Ok(mut mouse_state) = mouse_state.lock() {
                mouse_state.reset_interaction_state();
            }
        }
        if was_open {
            ctx.notify();
        }
        was_open
    }

    fn image_preview_target_at(
        &self,
        position: &WithinModel<Point>,
        ctx: &mut ViewContext<Self>,
    ) -> Option<ImagePreviewTarget> {
        {
            let model = self.model.lock();
            if self.terminal_is_selecting(&model, ctx) || self.is_navigated_away_from_window(ctx) {
                return None;
            }
            if let Some((image_id, path)) = model.kitty_placeholder_image_at_point(position) {
                return Some(ImagePreviewTarget::Thumbnail {
                    image_id,
                    path: path.map(PathBuf::from),
                });
            }
        }

        if !self.highlighted_link.as_ref()?.contains(position) {
            return None;
        }
        let path = self.highlighted_link_path()?;
        is_previewable_image_path(&path).then_some(ImagePreviewTarget::FileLink { path })
    }

    /// The local file the underlined link points to, if it points to one.
    fn highlighted_link_path(&self) -> Option<PathBuf> {
        match self.highlighted_link.as_ref()? {
            #[cfg(feature = "local_fs")]
            GridHighlightedLink::File(file_link) => {
                Some(file_link.get_inner().absolute_path.clone())
            }
            GridHighlightedLink::Hyperlink { uri, .. } => file_uri_path(uri),
            GridHighlightedLink::Url(_) => None,
        }
    }

    /// Opens, switches or closes the card to match what the mouse is on.
    fn reconcile_image_preview(&mut self, ctx: &mut ViewContext<Self>) {
        let state = &mut self.image_preview;
        let open_target = state.open.as_ref().map(|open| open.target.clone());

        // While the mouse is on the card, it stays and nothing else opens.
        if state.card_hovered && open_target.is_some() {
            state.cancel_close_timer();
            state.cancel_pending();
            return;
        }

        let wanted = state.hovered.clone();
        if wanted.is_some() && wanted == open_target {
            state.cancel_close_timer();
            state.cancel_pending();
            return;
        }

        // The open card is no longer wanted: close it after a moment, unless the mouse moves
        // onto it or back to its picture first.
        if open_target.is_some() && state.close_timer.is_none() {
            state.close_timer = Some(ctx.spawn_abortable(
                Timer::after(CLOSE_DELAY),
                |me, _, ctx| {
                    me.image_preview.close_timer = None;
                    me.close_image_preview_if_unwanted(ctx);
                },
                |_, _| (),
            ));
        }

        let Some(target) = wanted else {
            state.cancel_pending();
            return;
        };
        if state
            .pending
            .as_ref()
            .is_some_and(|pending| pending.target == target)
        {
            return;
        }
        state.cancel_pending();
        let delay = if open_target.is_some() {
            SWITCH_DELAY
        } else {
            OPEN_DELAY
        };
        let timer_target = target.clone();
        let task = ctx.spawn_abortable(
            Timer::after(delay),
            move |me, _, ctx| me.load_image_preview(timer_target, ctx),
            |_, _| (),
        );
        state.pending = Some(PendingImagePreview { target, task });
    }

    fn close_image_preview_if_unwanted(&mut self, ctx: &mut ViewContext<Self>) {
        let state = &self.image_preview;
        let Some(open) = &state.open else {
            return;
        };
        if state.card_hovered || state.hovered.as_ref() == Some(&open.target) {
            return;
        }
        self.hide_image_preview_card(ctx);
    }

    /// The asset to show for a target, and what to say about it.
    fn image_preview_source(
        &self,
        target: &ImagePreviewTarget,
    ) -> Option<(AssetSource, ImageDetails)> {
        if let Some(path) = target.file_path() {
            // A thumbnail drawn from a smaller copy is about the file it was copied from: show
            // that file, or the copy when the card can't decode the original (HEIC, TIFF, ...).
            let original = matches!(target, ImagePreviewTarget::Thumbnail { .. })
                .then(|| copied_from(path))
                .flatten();
            let (picture, about) = match original.as_deref() {
                Some(original) if is_previewable_image_path(original) => (original, original),
                Some(original) => (path, original),
                None => (path, path),
            };
            if let Some(found) = self.image_file_preview_source(picture, about) {
                return Some(found);
            }
        }
        match target {
            ImagePreviewTarget::Thumbnail { image_id, .. } => Some((
                thumbnail_source(*image_id),
                self.thumbnail_details(*image_id),
            )),
            ImagePreviewTarget::FileLink { .. } => None,
        }
    }

    /// The card for the picture in the file `picture`, saying it is the file `about` (the same
    /// file, or the one `picture` was copied from).
    fn image_file_preview_source(
        &self,
        picture: &Path,
        about: &Path,
    ) -> Option<(AssetSource, ImageDetails)> {
        let metadata = std::fs::metadata(picture).ok()?;
        if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
            return None;
        }
        let (source, size_key) = preview_file_source(picture, &metadata);
        if picture == about {
            let pixel_size = ORIGINAL_SIZES
                .lock()
                .ok()
                .and_then(|sizes| sizes.get(&size_key).copied());
            return Some((
                source,
                ImageDetails {
                    path: Some(about.to_path_buf()),
                    file_bytes: Some(metadata.len()),
                    pixel_size,
                    size_key: Some(size_key),
                },
            ));
        }
        // The copy's pixel size is not the original's, so the card leaves it out.
        let file_bytes = std::fs::metadata(about)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .map(|metadata| metadata.len());
        Some((
            source,
            ImageDetails {
                path: Some(about.to_path_buf()),
                file_bytes,
                pixel_size: None,
                size_key: None,
            },
        ))
    }

    fn thumbnail_details(&self, image_id: u32) -> ImageDetails {
        let model = self.model.lock();
        let pixel_size = match model.image_id_to_metadata.get(&image_id) {
            Some(StoredImageMetadata::Kitty(metadata)) => {
                let size = metadata.image_size;
                (size.x() >= 1. && size.y() >= 1.).then(|| (size.x() as u32, size.y() as u32))
            }
            _ => None,
        };
        ImageDetails {
            pixel_size,
            ..Default::default()
        }
    }

    /// The open delay has passed: load the picture, and open the card once it is ready.
    fn load_image_preview(&mut self, target: ImagePreviewTarget, ctx: &mut ViewContext<Self>) {
        self.image_preview.pending = None;
        if self.image_preview.hovered.as_ref() != Some(&target) {
            return;
        }
        let Some((source, details)) = self.image_preview_source(&target) else {
            return;
        };
        self.load_image_preview_source(target, source, details, ctx);
    }

    fn load_image_preview_source(
        &mut self,
        target: ImagePreviewTarget,
        source: AssetSource,
        details: ImageDetails,
        ctx: &mut ViewContext<Self>,
    ) {
        let state = AssetCache::as_ref(ctx).load_asset::<ImageType>(source.clone());
        match state {
            AssetState::Loaded { .. } => self.show_image_preview(target, source, details, ctx),
            AssetState::Loading { handle } => {
                let Some(loaded) = handle.when_loaded(AssetCache::as_ref(ctx)) else {
                    return;
                };
                let pending_target = target.clone();
                let task = ctx.spawn_abortable(
                    loaded,
                    move |me, (), ctx| {
                        me.image_preview.pending = None;
                        if me.image_preview.hovered.as_ref() == Some(&target) {
                            me.load_image_preview_source(target, source, details, ctx);
                        }
                    },
                    |_, _| (),
                );
                self.image_preview.pending = Some(PendingImagePreview {
                    target: pending_target,
                    task,
                });
            }
            AssetState::FailedToLoad(_) | AssetState::Evicted => {
                // A file that can't be read: show the copy the terminal has, if it has one.
                if let ImagePreviewTarget::Thumbnail { image_id, .. } = &target {
                    let fallback = thumbnail_source(*image_id);
                    if fallback != source
                        && matches!(
                            AssetCache::as_ref(ctx).load_asset::<ImageType>(fallback.clone()),
                            AssetState::Loaded { .. }
                        )
                    {
                        let details = self.thumbnail_details(*image_id);
                        self.show_image_preview(target, fallback, details, ctx);
                    }
                }
            }
        }
    }

    fn show_image_preview(
        &mut self,
        target: ImagePreviewTarget,
        source: AssetSource,
        details: ImageDetails,
        ctx: &mut ViewContext<Self>,
    ) {
        remember_preview_source(&source, ctx);
        let state = &mut self.image_preview;
        if let Ok(mut gesture) = state.gesture.lock() {
            *gesture = CardGesture::default();
        }
        if state.open.is_none() {
            for mouse_state in [
                &state.card_mouse_state,
                &state.show_in_finder_mouse_state,
                &state.open_in_preview_mouse_state,
            ] {
                if let Ok(mut mouse_state) = mouse_state.lock() {
                    mouse_state.reset_interaction_state();
                }
            }
            state.card_hovered = false;
        }
        state.open = Some(OpenImagePreview {
            target,
            source,
            details,
            link_anchor: Cell::new(None),
        });
        state.cancel_close_timer();
        ctx.notify();
    }

    /// Adds the open card, if any, to the terminal view's stack.
    pub(super) fn render_image_preview(
        &self,
        stack: &mut Stack,
        appearance: &Appearance,
        app: &AppContext,
    ) {
        let Some(open) = &self.image_preview.open else {
            return;
        };
        let anchor_id = open.target.anchor_position_id();
        let anchor = match &open.target {
            // The picture must have been on screen in the last frame.
            ImagePreviewTarget::Thumbnail { .. } => {
                app.element_position_by_id_at_last_frame(self.window_id, &anchor_id)
            }
            ImagePreviewTarget::FileLink { path } => {
                if self.highlighted_link_path().as_deref() == Some(path.as_path())
                    && let Some(rect) =
                        app.element_position_by_id_at_last_frame(self.window_id, &anchor_id)
                {
                    open.link_anchor.set(Some(rect));
                }
                open.link_anchor.get()
            }
        };
        let Some(anchor) = anchor else {
            return;
        };
        let Some(window) = app.window_bounds(&self.window_id) else {
            return;
        };
        let AssetState::Loaded { data } =
            AssetCache::as_ref(app).load_asset::<ImageType>(open.source.clone())
        else {
            return;
        };
        let Some(image_size) = data.image_size() else {
            return;
        };
        let (long_side, user_sized) = long_side();
        let Some(placement) = card_placement(
            anchor,
            window.size(),
            image_size.to_f32(),
            long_side,
            user_sized,
        ) else {
            return;
        };

        let card = self.render_image_preview_card(open, placement, appearance);
        if matches!(open.target, ImagePreviewTarget::FileLink { .. }) {
            // Placed from where the path was, which stays known after its underline goes.
            let Some(terminal) = app
                .element_position_by_id_at_last_frame(self.window_id, self.terminal_position_id())
            else {
                return;
            };
            let top = if placement.above {
                anchor.min_y() - CARD_GAP - placement.size.y()
            } else {
                anchor.max_y() + CARD_GAP
            };
            stack.add_positioned_overlay_child(
                card,
                OffsetPositioning::offset_from_parent(
                    vec2f(anchor.min_x(), top) - terminal.origin(),
                    ParentOffsetBounds::WindowByPosition,
                    ParentAnchor::TopLeft,
                    ChildAnchor::TopLeft,
                ),
            );
            return;
        }
        let (y_anchors, y_offset) = if placement.above {
            (
                AnchorPair::new(YAxisAnchor::Top, YAxisAnchor::Bottom),
                -CARD_GAP,
            )
        } else {
            (
                AnchorPair::new(YAxisAnchor::Bottom, YAxisAnchor::Top),
                CARD_GAP,
            )
        };
        stack.add_positioned_overlay_child(
            card,
            OffsetPositioning::from_axes(
                PositioningAxis::relative_to_stack_child(
                    anchor_id.clone(),
                    PositionedElementOffsetBounds::WindowByPosition,
                    OffsetType::Pixel(0.),
                    AnchorPair::new(XAxisAnchor::Left, XAxisAnchor::Left),
                )
                .with_conditional_anchor(),
                PositioningAxis::relative_to_stack_child(
                    anchor_id,
                    PositionedElementOffsetBounds::WindowByPosition,
                    OffsetType::Pixel(y_offset),
                    y_anchors,
                )
                .with_conditional_anchor(),
            ),
        );
    }

    fn render_image_preview_card(
        &self,
        open: &OpenImagePreview,
        placement: CardPlacement,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let state = &self.image_preview;
        let theme = appearance.theme();
        let font_family = appearance.ui_font_family();
        let path = open.details.path.clone();
        let name = path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned());
        let pixel_size = open.details.pixel_size.or_else(|| {
            let key = open.details.size_key.as_ref()?;
            ORIGINAL_SIZES.lock().ok()?.get(key).copied()
        });
        let details = details_text(pixel_size, open.details.file_bytes);
        let style = CardStyle {
            background: theme.surface_2().into_solid(),
            border: theme.outline().into_solid(),
        };
        let source = open.source.clone();
        let gesture = state.gesture.clone();
        let finder_state = state.show_in_finder_mouse_state.clone();
        let preview_state = state.open_in_preview_mouse_state.clone();
        let grip_at_top = placement.above;

        Hoverable::new(state.card_mouse_state.clone(), move |mouse_state| {
            let overlay = mouse_state.is_hovered().then(|| {
                render_card_overlay(CardOverlay {
                    name,
                    details,
                    path,
                    finder_state,
                    preview_state,
                    grip_at_top,
                    font_family,
                })
            });
            ImagePreviewCard {
                source,
                size: placement.size,
                gesture,
                style,
                overlay,
                grip_at_top,
                origin: None,
                child_max_z_index: None,
                fit: Vector2F::zero(),
            }
            .finish()
        })
        .on_hover(|hovered, ctx, _, _| {
            ctx.dispatch_typed_action(TerminalAction::ImagePreviewCardHovered(hovered));
        })
        .finish()
    }
}

struct CardOverlay {
    name: Option<String>,
    details: Option<String>,
    path: Option<PathBuf>,
    finder_state: MouseStateHandle,
    preview_state: MouseStateHandle,
    grip_at_top: bool,
    font_family: warpui::fonts::FamilyId,
}

/// The name, size and buttons shown over the picture while the mouse is on the card.
fn render_card_overlay(overlay: CardOverlay) -> Box<dyn Element> {
    let CardOverlay {
        name,
        details,
        path,
        finder_state,
        preview_state,
        grip_at_top,
        font_family,
    } = overlay;

    let mut info = Flex::column().with_spacing(1.);
    if let Some(name) = name {
        info.add_child(
            Text::new(name, font_family, 12.)
                .soft_wrap(false)
                .with_color(OVERLAY_TEXT)
                .with_style(Properties::default().weight(Weight::Semibold))
                .finish(),
        );
    }
    if let Some(details) = details {
        info.add_child(
            Text::new(details, font_family, 11.)
                .soft_wrap(false)
                .with_color(OVERLAY_DETAIL_TEXT)
                .finish(),
        );
    }
    // Room for the grip when it is in the top corner.
    let top_right_padding = if grip_at_top { GRIP_SIZE + 12. } else { 12. };
    let top = Container::new(info.finish())
        .with_padding_top(10.)
        .with_padding_left(12.)
        .with_padding_right(top_right_padding)
        .finish();

    let mut buttons = Flex::row().with_spacing(6.);
    if let Some(path) = path {
        let finder_label = if cfg!(target_os = "macos") {
            "Show in Finder"
        } else {
            "Show in folder"
        };
        let preview_label = if cfg!(target_os = "macos") {
            "Open in Preview"
        } else {
            "Open"
        };
        buttons.add_child(render_pill(
            finder_label,
            finder_state,
            TerminalAction::ShowInFileExplorer(path.clone()),
            font_family,
        ));
        buttons.add_child(render_pill(
            preview_label,
            preview_state,
            TerminalAction::OpenImageInPreview(path),
            font_family,
        ));
    }
    let bottom_right_padding = if grip_at_top { 10. } else { GRIP_SIZE + 10. };
    let bottom = Container::new(buttons.finish())
        .with_padding_bottom(10.)
        .with_padding_left(10.)
        .with_padding_right(bottom_right_padding)
        .finish();

    Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_child(top)
        .with_child(bottom)
        .finish()
}

fn render_pill(
    label: &'static str,
    mouse_state: MouseStateHandle,
    action: TerminalAction,
    font_family: warpui::fonts::FamilyId,
) -> Box<dyn Element> {
    Hoverable::new(mouse_state, |state| {
        let background = if state.is_hovered() {
            PILL_HOVER_BACKGROUND
        } else {
            PILL_BACKGROUND
        };
        Container::new(
            Text::new(label, font_family, 11.)
                .soft_wrap(false)
                .with_color(PILL_TEXT)
                .with_style(Properties::default().weight(Weight::Medium))
                .finish(),
        )
        .with_horizontal_padding(8.)
        .with_vertical_padding(3.)
        .with_background_color(background)
        .with_border(Border::all(1.).with_border_color(PILL_BORDER))
        .with_corner_radius(CornerRadius::with_all(Radius::Percentage(50.)))
        .finish()
    })
    .with_cursor(Cursor::PointingHand)
    .on_click(move |ctx, _, _| ctx.dispatch_typed_action(action.clone()))
    .finish()
}

#[derive(Clone, Copy)]
struct CardStyle {
    background: ColorU,
    border: ColorU,
}

/// The card: the picture with zoom and pan, the overlays while hovered, and the resize grip.
struct ImagePreviewCard {
    source: AssetSource,
    size: Vector2F,
    gesture: CardGestureHandle,
    style: CardStyle,
    overlay: Option<Box<dyn Element>>,
    grip_at_top: bool,
    origin: Option<UiPoint>,
    child_max_z_index: Option<ZIndex>,
    /// The picture's size at zoom 1, from the last paint.
    fit: Vector2F,
}

impl ImagePreviewCard {
    fn grip_rect(&self, card: RectF) -> RectF {
        let x = card.max_x() - GRIP_SIZE - 2.;
        let y = if self.grip_at_top {
            card.min_y() + 2.
        } else {
            card.max_y() - GRIP_SIZE - 2.
        };
        RectF::new(vec2f(x, y), vec2f(GRIP_SIZE, GRIP_SIZE))
    }

    fn static_image(&self, ctx: &mut PaintContext, app: &AppContext) -> Option<Arc<StaticImage>> {
        let bounds = (self.size * ctx.scene.scale_factor()).to_i32();
        let image = ImageCache::as_ref(app).image(
            self.source.clone(),
            bounds,
            FitType::Contain,
            AnimatedImageBehavior::FirstFramePreview,
            CacheOption::Original,
            ctx.max_texture_dimension_2d,
            AssetCache::as_ref(app),
        );
        match image {
            AssetState::Loaded { data } => match data.as_ref() {
                Image::Static(image) => Some(image.clone()),
                Image::Animated(animated) => animated
                    .get_current_frame(0)
                    .ok()
                    .map(|(frame, _)| frame.clone()),
            },
            AssetState::Loading { handle } => {
                ctx.repaint_after_load(handle);
                None
            }
            AssetState::Evicted | AssetState::FailedToLoad(_) => None,
        }
    }

    fn paint_scrims(&self, card: RectF, ctx: &mut PaintContext) {
        let radius = Radius::Pixels(CARD_CORNER_RADIUS);
        let top_height = 58_f32.min(card.height() / 2.);
        ctx.scene
            .draw_rect_without_hit_recording(RectF::new(
                card.origin(),
                vec2f(card.width(), top_height),
            ))
            .with_background(Fill::Gradient {
                start: vec2f(0., 0.),
                end: vec2f(0., 1.),
                start_color: SCRIM_COLOR,
                end_color: SCRIM_CLEAR,
            })
            .with_corner_radius(CornerRadius::with_top(radius));
        let bottom_height = 54_f32.min(card.height() / 2.);
        ctx.scene
            .draw_rect_without_hit_recording(RectF::new(
                vec2f(card.min_x(), card.max_y() - bottom_height),
                vec2f(card.width(), bottom_height),
            ))
            .with_background(Fill::Gradient {
                start: vec2f(0., 0.),
                end: vec2f(0., 1.),
                start_color: SCRIM_CLEAR,
                end_color: SCRIM_COLOR,
            })
            .with_corner_radius(CornerRadius::with_bottom(radius));
    }

    /// A small triangle of dots in the grip's corner, like a window's resize grabber.
    fn paint_grip(&self, card: RectF, ctx: &mut PaintContext) {
        let grip = self.grip_rect(card);
        let dot = 2.;
        let step = 4.;
        for row in 0..3_u8 {
            for col in 0..=row {
                // Dots fill the corner of the grip that touches the card's corner.
                let x = grip.max_x() - 4. - f32::from(col) * step;
                let from_edge = 4. + f32::from(row - col) * step;
                let y = if self.grip_at_top {
                    grip.min_y() + from_edge - dot
                } else {
                    grip.max_y() - from_edge
                };
                ctx.scene
                    .draw_rect_without_hit_recording(RectF::new(vec2f(x - dot, y), vec2f(dot, dot)))
                    .with_background(Fill::Solid(GRIP_COLOR))
                    .with_corner_radius(CornerRadius::with_all(Radius::Percentage(50.)));
            }
        }
    }
}

impl Element for ImagePreviewCard {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(
            self.size.x().min(constraint.max.x()).max(0.),
            self.size.y().min(constraint.max.y()).max(0.),
        );
        self.size = size;
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.layout(SizeConstraint::new(size, size), ctx, app);
        }
        size
    }

    fn after_layout(&mut self, ctx: &mut AfterLayoutContext, app: &AppContext) {
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.after_layout(ctx, app);
        }
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(UiPoint::from_vec2f(origin, ctx.scene.z_index()));
        let card = RectF::new(origin, self.size);
        let radius = Radius::Pixels(CARD_CORNER_RADIUS);

        ctx.scene
            .draw_rect_with_hit_recording(card)
            .with_background(Fill::Solid(self.style.background))
            .with_corner_radius(CornerRadius::with_all(radius))
            .with_drop_shadow(DropShadow {
                color: CARD_SHADOW,
                offset: vec2f(0., 10.),
                blur_radius: 28.,
                spread_radius: 0.,
            });

        if let Some(image) = self.static_image(ctx, app) {
            let native = image.size().to_f32();
            self.fit = contain_fit(native, self.size);
            let gesture = self
                .gesture
                .lock()
                .map(|gesture| *gesture)
                .unwrap_or_default();
            let shown = self.fit * gesture.zoom;
            let image_rect = RectF::new(card.center() + gesture.offset - shown * 0.5, shown);
            if gesture.is_zoomed() {
                // The clip can't be rounded: keep its corners inside the card's rounded ones.
                let inset = CARD_CORNER_RADIUS * (1. - std::f32::consts::FRAC_1_SQRT_2);
                let clip = RectF::new(
                    card.origin() + vec2f(inset, inset),
                    card.size() - vec2f(2. * inset, 2. * inset),
                );
                ctx.scene
                    .start_layer(ClipBounds::BoundedByActiveLayerAnd(clip));
                ctx.scene
                    .draw_image(image_rect, image, 1., CornerRadius::default());
            } else {
                ctx.scene
                    .start_layer(ClipBounds::BoundedByActiveLayerAnd(card));
                ctx.scene
                    .draw_image(image_rect, image, 1., CornerRadius::with_all(radius));
            }
            ctx.scene.stop_layer();
        }

        // Overlays, border and grip go above the picture.
        ctx.scene
            .start_layer(ClipBounds::BoundedByActiveLayerAnd(card));
        if self.overlay.is_some() {
            self.paint_scrims(card, ctx);
        }
        ctx.scene
            .draw_rect_without_hit_recording(card)
            .with_border(Border::all(1.).with_border_color(self.style.border))
            .with_corner_radius(CornerRadius::with_all(radius));
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.paint(origin, ctx, app);
            self.paint_grip(card, ctx);
        }
        self.child_max_z_index = Some(ctx.scene.max_active_z_index());
        ctx.scene.stop_layer();
    }

    fn size(&self) -> Option<Vector2F> {
        Some(self.size)
    }

    fn origin(&self) -> Option<UiPoint> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        if let Some(overlay) = self.overlay.as_mut()
            && overlay.dispatch_event(event, ctx, app)
        {
            return true;
        }
        let (Some(origin), Some(top_z_index)) = (self.origin, self.child_max_z_index) else {
            return false;
        };
        let card = RectF::new(origin.xy(), self.size);
        // On the card, and not under something drawn above it.
        let on_card = |position: Vector2F, ctx: &EventContext| {
            card.contains_point(position)
                && !ctx.is_covered(UiPoint::from_vec2f(position, top_z_index))
        };
        let Ok(mut gesture) = self.gesture.lock() else {
            return false;
        };

        match event.raw_event() {
            Event::Magnify {
                position,
                magnification,
                ..
            } if on_card(*position, ctx) => {
                gesture.zoom_about(
                    1. + magnification,
                    *position - card.center(),
                    self.size,
                    self.fit,
                );
                ctx.notify();
                true
            }
            Event::ScrollWheel {
                position,
                delta,
                precise,
                ..
            } if on_card(*position, ctx) => {
                if gesture.is_zoomed() {
                    let delta = if *precise {
                        *delta
                    } else {
                        *delta * SCROLL_LINE_POINTS
                    };
                    gesture.pan(delta, self.size, self.fit);
                    ctx.notify();
                }
                // Scrolling over the card never scrolls the terminal under it.
                true
            }
            Event::LeftMouseDown {
                position,
                click_count,
                ..
            } if on_card(*position, ctx) => {
                if self.overlay.is_some() && self.grip_rect(card).contains_point(*position) {
                    gesture.drag = Some(CardDrag::Resize {
                        start: *position,
                        start_size: self.size,
                    });
                } else if *click_count >= 2 {
                    if gesture.is_zoomed() {
                        gesture.reset_zoom();
                    } else {
                        gesture.zoom_about(2., *position - card.center(), self.size, self.fit);
                    }
                    gesture.drag = None;
                    ctx.notify();
                } else if gesture.is_zoomed() {
                    gesture.drag = Some(CardDrag::Pan { last: *position });
                }
                true
            }
            Event::LeftMouseDragged { position, .. } => match gesture.drag {
                Some(CardDrag::Pan { last }) => {
                    gesture.pan(*position - last, self.size, self.fit);
                    gesture.drag = Some(CardDrag::Pan { last: *position });
                    ctx.notify();
                    true
                }
                Some(CardDrag::Resize { start, start_size }) => {
                    if let Some(long_side) =
                        resized_long_side(start, *position, start_size, self.grip_at_top)
                    {
                        ctx.dispatch_typed_action(TerminalAction::ResizeImagePreview(long_side));
                    }
                    true
                }
                None => false,
            },
            Event::LeftMouseUp { .. } => gesture.drag.take().is_some(),
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "image_preview_tests.rs"]
mod tests;
