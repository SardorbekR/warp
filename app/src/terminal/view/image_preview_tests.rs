use super::*;

fn assert_near(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1e-3,
        "expected {expected}, got {actual}"
    );
}

fn assert_vec_near(actual: Vector2F, expected: Vector2F) {
    assert_near(actual.x(), expected.x());
    assert_near(actual.y(), expected.y());
}

#[test]
fn recognizes_image_files_by_extension() {
    assert!(is_previewable_image_path(Path::new("/tmp/shot.png")));
    assert!(is_previewable_image_path(Path::new("photo.JPEG")));
    assert!(is_previewable_image_path(Path::new("a/b.webp")));
    assert!(!is_previewable_image_path(Path::new("notes.md")));
    assert!(!is_previewable_image_path(Path::new("png")));
    assert!(!is_previewable_image_path(Path::new("photo.heic")));

    assert!(may_name_image_file("see ./docs/Shot.PNG,"));
    assert!(!may_name_image_file("src/main.rs"));
}

#[test]
fn reads_the_path_of_file_uris() {
    assert_eq!(
        file_uri_path("file:///Users/me/My%20Shot.png"),
        Some(PathBuf::from("/Users/me/My Shot.png"))
    );
    // A host name in the URI is ignored.
    assert_eq!(
        file_uri_path("file://macbook.local/tmp/a.png"),
        Some(PathBuf::from("/tmp/a.png"))
    );
    assert_eq!(file_uri_path("https://example.com/a.png"), None);
    assert_eq!(file_uri_path("not a uri"), None);
}

#[test]
fn fits_a_picture_inside_the_card_keeping_its_shape() {
    assert_vec_near(
        contain_fit(vec2f(200., 100.), vec2f(100., 100.)),
        vec2f(100., 50.),
    );
    assert_vec_near(
        contain_fit(vec2f(100., 400.), vec2f(100., 100.)),
        vec2f(25., 100.),
    );
    assert_vec_near(
        contain_fit(vec2f(0., 10.), vec2f(100., 100.)),
        Vector2F::zero(),
    );
}

fn window() -> Vector2F {
    vec2f(1200., 800.)
}

fn anchor_at(y: f32) -> RectF {
    RectF::new(vec2f(100., y), vec2f(80., 72.))
}

#[test]
fn the_card_goes_above_the_picture_when_it_fits_there() {
    let placement = card_placement(anchor_at(600.), window(), vec2f(1600., 1000.), 440., false)
        .expect("placement");
    assert!(placement.above);
    assert_vec_near(placement.size, vec2f(440., 275.));
}

#[test]
fn the_card_goes_below_when_there_is_no_room_above() {
    let placement = card_placement(anchor_at(40.), window(), vec2f(1600., 1000.), 440., false)
        .expect("placement");
    assert!(!placement.above);
    assert_vec_near(placement.size, vec2f(440., 275.));
}

#[test]
fn the_card_shrinks_to_the_bigger_side_when_it_fits_on_neither() {
    // A tall picture next to a thumbnail in the middle of a short window.
    let short_window = vec2f(1200., 500.);
    let anchor = RectF::new(vec2f(100., 200.), vec2f(80., 72.));
    let placement =
        card_placement(anchor, short_window, vec2f(1000., 2000.), 440., false).expect("placement");
    // Above: 200 - 6 - 8 = 186. Below: 500 - 272 - 6 - 8 = 214.
    assert!(!placement.above);
    assert_near(placement.size.y(), 214.);
    assert_near(placement.size.x(), 107.);
}

#[test]
fn a_small_picture_is_not_blown_up_unless_the_user_resized_a_card() {
    let small = vec2f(200., 100.);
    let placement =
        card_placement(anchor_at(600.), window(), small, 440., false).expect("placement");
    // Its own size, but at least the smallest card.
    assert_vec_near(placement.size, vec2f(200., 120.));

    let placement =
        card_placement(anchor_at(600.), window(), small, 440., true).expect("placement");
    assert_vec_near(placement.size, vec2f(440., 220.));
}

#[test]
fn a_thin_picture_gets_a_card_tall_enough_for_the_overlays() {
    let placement = card_placement(anchor_at(600.), window(), vec2f(4000., 100.), 440., false)
        .expect("placement");
    assert_vec_near(placement.size, vec2f(440., MIN_SHORT_SIDE));
}

#[test]
fn no_card_when_the_window_has_no_room() {
    let short_window = vec2f(1200., 100.);
    let anchor = RectF::new(vec2f(100., 20.), vec2f(80., 60.));
    assert_eq!(
        card_placement(anchor, short_window, vec2f(1000., 1000.), 440., false),
        None
    );
    assert_eq!(
        card_placement(anchor_at(600.), window(), vec2f(0., 10.), 440., false),
        None
    );
    assert_eq!(
        card_placement(anchor_at(600.), window(), vec2f(10., 10.), f32::NAN, false),
        None
    );
}

#[test]
fn zooming_keeps_the_point_under_the_fingers_in_place() {
    let card = vec2f(400., 300.);
    let fit = vec2f(400., 300.);
    let mut gesture = CardGesture::default();
    let focus = vec2f(100., 50.);
    gesture.zoom_about(2., focus, card, fit);
    assert_near(gesture.zoom, 2.);
    // The picture point under the focus was at focus / 1 from the center; it is still there.
    let picture_point = (focus - gesture.offset) / gesture.zoom;
    assert_vec_near(picture_point, focus);
    assert_vec_near(gesture.offset, vec2f(-100., -50.));
}

#[test]
fn zoom_stays_between_the_whole_picture_and_the_maximum() {
    let card = vec2f(400., 300.);
    let mut gesture = CardGesture::default();
    gesture.zoom_about(0.5, vec2f(50., 50.), card, card);
    assert_eq!(gesture, CardGesture::default());

    gesture.zoom_about(1000., Vector2F::zero(), card, card);
    assert_near(gesture.zoom, MAX_ZOOM);

    gesture.zoom_about(f32::NAN, Vector2F::zero(), card, card);
    assert_near(gesture.zoom, MAX_ZOOM);
}

#[test]
fn panning_stops_at_the_pictures_edges() {
    let card = vec2f(400., 300.);
    let mut gesture = CardGesture::default();
    // Not zoomed: nothing to move.
    gesture.pan(vec2f(50., 50.), card, card);
    assert_eq!(gesture.offset, Vector2F::zero());

    gesture.zoom_about(2., Vector2F::zero(), card, card);
    gesture.pan(vec2f(1000., -1000.), card, card);
    // Shown at 800 x 600: it can move 200 and 150 each way.
    assert_vec_near(gesture.offset, vec2f(200., -150.));
}

#[test]
fn a_letterboxed_picture_only_pans_where_it_overflows() {
    let card = vec2f(400., 300.);
    let fit = vec2f(150., 300.);
    let mut gesture = CardGesture::default();
    gesture.zoom_about(2., Vector2F::zero(), card, fit);
    gesture.pan(vec2f(500., 500.), card, fit);
    // 300 wide on a 400 card: no room to move sideways.
    assert_vec_near(gesture.offset, vec2f(0., 150.));
}

#[test]
fn dragging_the_grip_away_from_the_card_grows_it() {
    let start = vec2f(500., 500.);
    let size = vec2f(400., 200.);
    // Bottom grip: right and down grow it.
    assert_near(
        resized_long_side(start, vec2f(600., 500.), size, false).expect("size"),
        500.,
    );
    assert_near(
        resized_long_side(start, vec2f(500., 600.), size, false).expect("size"),
        600.,
    );
    // Top grip: up grows it, down shrinks it.
    assert_near(
        resized_long_side(start, vec2f(500., 450.), size, true).expect("size"),
        500.,
    );
    assert_near(
        resized_long_side(start, vec2f(500., 550.), size, true).expect("size"),
        300.,
    );
    // Left shrinks it, whichever corner the grip is in.
    assert_near(
        resized_long_side(start, vec2f(400., 500.), size, false).expect("size"),
        300.,
    );
    // Limits.
    assert_near(
        resized_long_side(start, vec2f(-5000., -5000.), size, false).expect("size"),
        MIN_LONG_SIDE,
    );
    assert_near(
        resized_long_side(start, vec2f(9000., 500.), size, false).expect("size"),
        MAX_LONG_SIDE,
    );
    assert_eq!(
        resized_long_side(start, start, Vector2F::zero(), false),
        None
    );
}

#[test]
fn describes_the_picture_size_and_file_size() {
    assert_eq!(
        details_text(Some((1179, 2556)), Some(412_000)),
        Some("1179 × 2556 · 412 KB".to_owned())
    );
    assert_eq!(
        details_text(Some((10, 20)), None),
        Some("10 × 20".to_owned())
    );
    assert_eq!(details_text(None, Some(999)), Some("999 B".to_owned()));
    assert_eq!(details_text(None, None), None);
    assert_eq!(human_bytes(2_500_000), "2.5 MB");
}

fn write_png(path: &Path, width: u32, height: u32) {
    image::RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 255]))
        .save_with_format(path, image::ImageFormat::Png)
        .expect("write png");
}

#[test]
fn decodes_a_file_into_raw_pixels_and_records_its_size() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("shot.png");
    write_png(&path, 6, 3);
    let bytes = decode_preview_file(&path, "test-small").expect("decode");
    assert!(bytes.starts_with(b"warp-img:rgba:6:3:"));
    assert_eq!(bytes.len(), "warp-img:rgba:6:3:".len() + 6 * 3 * 4);
    assert_eq!(
        ORIGINAL_SIZES.lock().expect("lock").get("test-small"),
        Some(&(6, 3))
    );
}

#[test]
fn large_files_are_shrunk_but_keep_their_full_size_for_the_card() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("wide.png");
    write_png(&path, 6144, 1000);
    let bytes = decode_preview_file(&path, "test-wide").expect("decode");
    assert!(bytes.starts_with(b"warp-img:rgba:3072:500:"));
    assert_eq!(
        ORIGINAL_SIZES.lock().expect("lock").get("test-wide"),
        Some(&(6144, 1000))
    );
}

#[test]
fn refuses_folders_and_files_that_are_not_images() {
    let dir = tempfile::tempdir().expect("temp dir");
    assert!(decode_preview_file(dir.path(), "test-dir").is_err());
    let path = dir.path().join("fake.png");
    std::fs::write(&path, b"not an image").expect("write");
    assert!(decode_preview_file(&path, "test-fake").is_err());
    assert!(decode_preview_file(&dir.path().join("missing.png"), "test-missing").is_err());
}

#[test]
fn a_copy_names_the_file_it_was_made_from_in_a_note_beside_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let original = dir.path().join("IMG_0001.HEIC");
    std::fs::write(&original, b"heic bytes").expect("write original");
    let copy = dir.path().join("1f2e3d.png");
    write_png(&copy, 4, 2);
    let note = dir.path().join("1f2e3d.png.source");

    // No note: not a copy.
    assert_eq!(copied_from(&copy), None);

    std::fs::write(&note, format!("{}\n", original.display())).expect("write note");
    assert_eq!(copied_from(&copy), Some(original.clone()));

    // A relative path, a missing file and the copy itself are ignored.
    std::fs::write(&note, "IMG_0001.HEIC").expect("write note");
    assert_eq!(copied_from(&copy), None);
    std::fs::write(&note, dir.path().join("gone.png").display().to_string()).expect("write note");
    assert_eq!(copied_from(&copy), None);
    std::fs::write(&note, copy.display().to_string()).expect("write note");
    assert_eq!(copied_from(&copy), None);
}

#[test]
fn photos_are_turned_the_way_their_metadata_says() {
    use image::ImageEncoder as _;

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("photo.jpg");
    // Stored 6 x 3, with EXIF orientation 6: shown turned 90 degrees clockwise, 3 x 6.
    let exif = [
        b"II*\0".as_slice(),
        &8_u32.to_le_bytes(),
        &1_u16.to_le_bytes(),
        &0x0112_u16.to_le_bytes(),
        &3_u16.to_le_bytes(),
        &1_u32.to_le_bytes(),
        &6_u16.to_le_bytes(),
        &[0, 0],
        &0_u32.to_le_bytes(),
    ]
    .concat();
    let pixels = image::RgbImage::from_pixel(6, 3, image::Rgb([200, 30, 30]));
    let mut file = std::fs::File::create(&path).expect("create");
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut file);
    encoder.set_exif_metadata(exif).expect("exif");
    encoder
        .write_image(pixels.as_raw(), 6, 3, image::ExtendedColorType::Rgb8)
        .expect("encode");
    drop(file);

    let bytes = decode_preview_file(&path, "test-photo").expect("decode");
    assert!(bytes.starts_with(b"warp-img:rgba:3:6:"));
    assert_eq!(
        ORIGINAL_SIZES.lock().expect("lock").get("test-photo"),
        Some(&(3, 6))
    );
}
