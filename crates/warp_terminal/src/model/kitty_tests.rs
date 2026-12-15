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
