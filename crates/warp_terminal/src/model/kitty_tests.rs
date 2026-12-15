use super::*;

/// A 4 x 2 red PNG, base64.
const PNG_4X2: &str = "iVBORw0KGgoAAAANSUhEUgAAAAQAAAACCAYAAAB/qH1jAAAAEklEQVR4nGP4z8DwHxkzoAsAAA8hD/EEN8afAAAAAElFTkSuQmCC";

fn action(command: &str) -> Result<KittyAction, KittyError> {
    let chunk = parse_kitty_chunk(command.as_bytes().to_vec());
    let message = KittyMessage::try_from(PendingKittyMessage {
        control_data: chunk.control_data,
        payload: vec![chunk.payload],
    })
    .map_err(KittyError::from)?;
    KittyAction::try_from(message)
}

#[test]
fn transmit_with_unicode_placeholder_makes_a_virtual_placement() {
    // What Claude Code sends for a 12 x 4 thumbnail.
    let result = action(&format!(
        "a=T,U=1,q=2,f=100,i=2896455,c=12,r=4,p=1;{PNG_4X2}"
    ));
    let Ok(KittyAction::StoreAndPlaceVirtual(store)) = result else {
        panic!("expected StoreAndPlaceVirtual, got {result:?}");
    };
    let placement = KittyVirtualPlacement {
        placement_id: 1,
        cols: 12,
        rows: 4,
    };
    assert_eq!(store.image_id, 2_896_455);
    assert_eq!(store.placement, placement);
    assert_eq!(store.image.metadata.virtual_placements, vec![placement]);
    assert_eq!(store.image.metadata.image_size, Vector2F::new(4.0, 2.0));
}

#[test]
fn put_with_unicode_placeholder_makes_a_virtual_placement() {
    let result = action("a=p,U=1,q=2,i=2896455,c=10,r=3,p=1");
    let Ok(KittyAction::PlaceVirtual(place)) = result else {
        panic!("expected PlaceVirtual, got {result:?}");
    };
    assert_eq!(place.image_id, 2_896_455);
    assert_eq!(
        place.placement,
        KittyVirtualPlacement {
            placement_id: 1,
            cols: 10,
            rows: 3,
        }
    );
}

#[test]
fn unicode_placeholder_needs_an_image_id() {
    assert!(matches!(
        action(&format!("a=T,U=1,f=100;{PNG_4X2}")),
        Err(KittyError::InvalidKittyAction(
            InvalidKittyAction::InvalidControlData(InvalidControlData::IdMissing)
        ))
    ));
    assert!(matches!(
        action("a=p,U=1,c=4,r=2"),
        Err(KittyError::InvalidKittyAction(
            InvalidKittyAction::InvalidControlData(InvalidControlData::IdMissing)
        ))
    ));
}

#[test]
fn transmit_without_unicode_placeholder_still_displays_at_the_cursor() {
    assert!(matches!(
        action(&format!("a=T,f=100,i=5;{PNG_4X2}")),
        Ok(KittyAction::StoreAndDisplay(_))
    ));
    assert!(matches!(
        action("a=p,i=5"),
        Ok(KittyAction::DisplayStoredImage(_))
    ));
}

#[test]
fn virtual_placements_are_replaced_by_id_removed_and_capped() {
    let mut metadata = KittyImageMetadata::default();
    let first = KittyVirtualPlacement {
        placement_id: 1,
        cols: 12,
        rows: 4,
    };
    metadata.upsert_virtual_placement(first);
    // Same placement id: replaced, not added.
    let resized = KittyVirtualPlacement { cols: 20, ..first };
    metadata.upsert_virtual_placement(resized);
    assert_eq!(metadata.virtual_placements, vec![resized]);
    // Placement id 0 means the first one; an unknown id finds none.
    assert_eq!(metadata.virtual_placement(0), Some(&resized));
    assert_eq!(metadata.virtual_placement(1), Some(&resized));
    assert_eq!(metadata.virtual_placement(2), None);

    for placement_id in 2..40 {
        metadata.upsert_virtual_placement(KittyVirtualPlacement {
            placement_id,
            cols: 1,
            rows: 1,
        });
    }
    assert_eq!(
        metadata.virtual_placements.len(),
        MAX_VIRTUAL_PLACEMENTS_PER_IMAGE
    );

    metadata.remove_virtual_placements(Some(39));
    assert_eq!(metadata.virtual_placement(39), None);
    assert_eq!(
        metadata.virtual_placements.len(),
        MAX_VIRTUAL_PLACEMENTS_PER_IMAGE - 1
    );
    metadata.remove_virtual_placements(None);
    assert!(metadata.virtual_placements.is_empty());
}

#[test]
fn placeholder_images_are_decoded_once_into_raw_pixels() {
    let result = action(&format!("a=T,U=1,q=2,f=100,i=9,c=4,r=2;{PNG_4X2}"));
    let Ok(KittyAction::StoreAndPlaceVirtual(store)) = result else {
        panic!("expected StoreAndPlaceVirtual, got {result:?}");
    };
    // Raw RGBA behind Warp's header: 4 x 2 pixels, 4 bytes each.
    assert!(store.image.data.starts_with(b"warp-img:"));
    assert!(store.image.data.ends_with(&[255, 0, 0, 255]));
    assert_eq!(store.image.metadata.image_size, Vector2F::new(4.0, 2.0));
    assert_eq!(store.image.metadata.source_path, None);
}

#[test]
fn large_placeholder_images_are_shrunk_but_keep_their_size() {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(4000, 1000, image::Rgba([0, 0, 255, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode png");
    let image = decode_for_placeholder(KittyImage {
        metadata: KittyImageMetadata::default(),
        data: png,
    })
    .expect("decode");
    assert_eq!(image.metadata.image_size, Vector2F::new(4000.0, 1000.0));
    let expected_bytes = (MAX_PLACEHOLDER_IMAGE_SIDE * (MAX_PLACEHOLDER_IMAGE_SIDE / 4) * 4) as usize;
    let header_len = image.data.len() - expected_bytes;
    assert!(image.data.starts_with(b"warp-img:rgba:1536:384:"));
    assert_eq!(header_len, "warp-img:rgba:1536:384:".len());
}

#[cfg(feature = "local_fs")]
#[test]
fn file_images_remember_their_path_and_refuse_special_files() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("shot.png");
    std::fs::write(
        &path,
        base64::engine::general_purpose::STANDARD
            .decode(PNG_4X2)
            .expect("png"),
    )
    .expect("write png");
    let encoded_path =
        base64::engine::general_purpose::STANDARD.encode(path.to_string_lossy().as_bytes());

    let result = action(&format!("a=T,U=1,q=1,f=100,t=f,i=11,c=4,r=2,p=1;{encoded_path}"));
    let Ok(KittyAction::StoreAndPlaceVirtual(store)) = result else {
        panic!("expected StoreAndPlaceVirtual, got {result:?}");
    };
    assert_eq!(
        store.image.metadata.source_path.as_deref(),
        Some(path.to_string_lossy().as_ref())
    );

    // A directory is not a regular file.
    let encoded_dir =
        base64::engine::general_purpose::STANDARD.encode(dir.path().to_string_lossy().as_bytes());
    assert!(matches!(
        action(&format!("a=T,U=1,q=1,f=100,t=f,i=12,c=4,r=2;{encoded_dir}")),
        Err(KittyError::InvalidKittyAction(
            InvalidKittyAction::InvalidKittyPayload(InvalidKittyPayload::FileError(_))
        ))
    ));
}
