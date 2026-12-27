use jiff::{civil::DateTime, tz::TimeZone};
use photogrouper_core::{
    board::{Board, Edit, GroupKind, Saved},
    model::{CaptureTime, Photo, SourceKind, TimeSource},
};

/// Three separate days of five photos each, plus one screenshot.
fn photos() -> Vec<Photo> {
    let mut out: Vec<Photo> = (0..15u32)
        .map(|i| photo(i, &format!("2025-0{}-10T10:{:02}:00", i / 5 + 1, i % 5)))
        .collect();
    let mut shot = photo(15, "2025-01-10T11:00:00");
    shot.kind = SourceKind::Screenshot;
    out.push(shot);
    out
}

fn photo(id: u32, local: &str) -> Photo {
    let local: DateTime = local.parse().unwrap();
    let utc = local.to_zoned_datetime(TimeZone::UTC).unwrap().timestamp();
    Photo {
        id,
        relative_path: format!("{id:02}.jpg"),
        size_bytes: 10,
        kind: SourceKind::Camera,
        time: Some(CaptureTime {
            local,
            utc,
            source: TimeSource::ExifLocal,
            offset_assumed: false,
        }),
        location: None,
        device: None,
        companions: Vec::new(),
        online_only: false,
    }
}

fn sizes(board: &Board) -> Vec<usize> {
    board
        .groups()
        .iter()
        .filter(|g| !g.kind.is_tray())
        .map(|g| g.photos.len())
        .collect()
}

fn id(board: &Board, index: usize) -> u32 {
    board.groups()[index].id
}

/// Every photo stays in exactly one group or tray.
fn assert_complete(board: &Board) {
    let mut ids: Vec<_> = board
        .groups()
        .iter()
        .flat_map(|g| g.photos.clone())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, (0..16).collect::<Vec<_>>());
}

#[test]
fn edits_can_be_undone_and_redone() {
    let mut board = Board::new(photos(), &Saved::default());
    assert_eq!(sizes(&board), [5, 5, 5]);

    board
        .apply(Edit::Merge {
            groups: vec![id(&board, 0), id(&board, 1)],
        })
        .unwrap();
    assert_eq!(sizes(&board), [10, 5]);
    board
        .apply(Edit::Split {
            group: id(&board, 0),
            at: 3,
        })
        .unwrap();
    assert_eq!(sizes(&board), [3, 7, 5]);
    board
        .apply(Edit::Move {
            photos: vec![15, 0],
            to: id(&board, 2),
        })
        .unwrap();
    // Groups are ordered by their earliest photo.
    assert_eq!(sizes(&board), [7, 2, 7]);
    board.apply(Edit::NewGroup { photos: vec![1, 2] }).unwrap();
    assert_eq!(sizes(&board), [7, 2, 7]);
    assert_complete(&board);

    for _ in 0..4 {
        board.undo();
    }
    assert_eq!(sizes(&board), [5, 5, 5]);
    assert!(!board.can_undo());
    board.redo();
    assert_eq!(sizes(&board), [10, 5]);
    assert_complete(&board);
}

#[test]
fn rejected_edits_change_nothing() {
    let mut board = Board::new(photos(), &Saved::default());
    let tray = board
        .groups()
        .iter()
        .find(|g| g.kind == GroupKind::Screenshots)
        .unwrap()
        .id;
    let first = id(&board, 0);
    assert!(
        board
            .apply(Edit::Merge {
                groups: vec![first]
            })
            .is_err()
    );
    assert!(
        board
            .apply(Edit::Merge {
                groups: vec![first, tray]
            })
            .is_err()
    );
    assert!(
        board
            .apply(Edit::Split {
                group: first,
                at: 0
            })
            .is_err()
    );
    assert!(
        board
            .apply(Edit::Move {
                photos: vec![99],
                to: first
            })
            .is_err()
    );
    assert!(
        board
            .apply(Edit::Rename {
                group: tray,
                name: "x".into()
            })
            .is_err()
    );
    assert_eq!(sizes(&board), [5, 5, 5]);
    assert!(!board.can_undo());
}

#[test]
fn recomputing_leaves_edited_groups_alone_and_work_survives_reload() {
    let mut board = Board::new(photos(), &Saved::default());
    board
        .apply(Edit::Rename {
            group: id(&board, 1),
            name: " Picnic ".into(),
        })
        .unwrap();
    board
        .apply(Edit::Exclude {
            photos: vec![0],
            excluded: true,
        })
        .unwrap();
    board.apply(Edit::Sensitivity { step: 1 }).unwrap();
    let picnic = |b: &Board| {
        b.groups()
            .iter()
            .find(|g| g.name.as_deref() == Some("Picnic"))
            .cloned()
            .unwrap()
    };
    assert_eq!(picnic(&board).photos, [5, 6, 7, 8, 9]);
    assert_complete(&board);

    let reloaded = Board::new(photos(), &board.saved());
    assert_eq!(picnic(&reloaded).photos, [5, 6, 7, 8, 9]);
    assert!(picnic(&reloaded).locked && reloaded.is_excluded(0));
    assert_eq!(reloaded.sensitivity(), 1);
    assert_eq!(reloaded.saved(), board.saved());
    assert_complete(&reloaded);
}
