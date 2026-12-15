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
    let expected_bytes =
        (MAX_PLACEHOLDER_IMAGE_SIDE * (MAX_PLACEHOLDER_IMAGE_SIDE / 4) * 4) as usize;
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

    let result = action(&format!(
        "a=T,U=1,q=1,f=100,t=f,i=11,c=4,r=2,p=1;{encoded_path}"
    ));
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

/// A shared memory object holding `bytes`, as a program sending `t=s` makes one.
#[cfg(all(feature = "local_fs", target_os = "linux"))]
fn shared_memory_object(name: &str, bytes: &[u8]) {
    use std::io::Write as _;
    use std::os::fd::{FromRawFd as _, OwnedFd};

    use nix::fcntl::OFlag;
    use nix::sys::mman::shm_open;
    use nix::sys::stat::Mode;

    let fd = shm_open(
        name,
        OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_RDWR,
        Mode::S_IRUSR | Mode::S_IWUSR,
    )
    .expect("create shared memory object");
    let mut file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    file.write_all(bytes).expect("fill shared memory object");
}

#[cfg(all(feature = "local_fs", target_os = "linux"))]
fn shared_memory_object_exists(name: &str) -> bool {
    use std::os::fd::{FromRawFd as _, OwnedFd};

    use nix::fcntl::OFlag;
    use nix::sys::mman::shm_open;
    use nix::sys::stat::Mode;

    shm_open(name, OFlag::O_RDONLY, Mode::empty())
        .map(|fd| drop(unsafe { OwnedFd::from_raw_fd(fd) }))
        .is_ok()
}

#[cfg(all(feature = "local_fs", target_os = "linux"))]
#[test]
fn shared_memory_images_are_read_once() {
    let name = format!("/warp-kitty-test-read-{}", std::process::id());
    let pixels = [255, 0, 0, 255, 0, 0, 255, 255];
    shared_memory_object(&name, &pixels);
    let encoded_name = base64::engine::general_purpose::STANDARD.encode(name.as_bytes());

    let result = action(&format!("a=t,q=2,f=32,s=2,v=1,t=s,i=21;{encoded_name}"));
    let Ok(KittyAction::StoreOnly(store)) = result else {
        panic!("expected StoreOnly, got {result:?}");
    };
    assert!(store.image.data.ends_with(&pixels));
    assert!(!shared_memory_object_exists(&name));
}

#[cfg(all(feature = "local_fs", target_os = "linux"))]
#[test]
fn shared_memory_images_of_impossible_size_are_refused() {
    let name = format!("/warp-kitty-test-huge-{}", std::process::id());
    shared_memory_object(&name, &[0; 8]);
    let encoded_name = base64::engine::general_purpose::STANDARD.encode(name.as_bytes());

    // 65535 x 65535 RGBA would be 16 GiB: refused before anything is mapped.
    let result = action(&format!(
        "a=t,q=2,f=32,s=65535,v=65535,t=s,i=22;{encoded_name}"
    ));
    assert!(matches!(
        result,
        Err(KittyError::InvalidKittyAction(
            InvalidKittyAction::InvalidKittyPayload(InvalidKittyPayload::ShmError(
                ShmError::InvalidObjectSize
            ))
        ))
    ));
    assert!(!shared_memory_object_exists(&name));
}
