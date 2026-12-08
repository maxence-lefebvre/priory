use super::*;

#[test]
fn a_move_line_with_neither_band_nor_place_is_refused_and_changes_nothing() {
    let mut db = memory();
    let expected = revision(&db).unwrap();
    let line: MoveLine = serde_json::from_str(&format!(
        r#"{{"move": {{"task": 1, "expected": {expected}}}}}"#
    ))
    .unwrap();

    let moved = move_line(&mut db, line.r#move);

    assert_eq!(moved, Err("move takes a band, a place or both".to_owned()));
    assert_eq!(revision(&db).unwrap(), expected);
}
