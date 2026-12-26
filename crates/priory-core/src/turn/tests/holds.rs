use super::*;

#[test]
fn a_long_or_multi_line_hold_reason_still_says_what_the_hold_waits_for() {
    let long = "a".repeat(300);
    for (kind, columns, values, condition) in [
        (
            "time",
            ", until",
            ", '2026-12-26T09:00:00Z'",
            "until 2026-12-26T09:00:00Z",
        ),
        (
            "merge",
            ", resource",
            ", 'github:o/r#3'",
            "waits for o/r#3 to merge",
        ),
    ] {
        for (reason, shown) in [
            (
                "one deploy a day\nthe second line",
                "one deploy a day".to_owned(),
            ),
            (
                long.as_str(),
                format!("{}\u{2026}", "a".repeat(WHY_CHARS - 9 - condition.len())),
            ),
        ] {
            let db = task("held");
            hold(&db, 1, kind, columns, values);
            db.execute("UPDATE holds SET reason = ?1", [reason])
                .unwrap();
            let why = turn_of(&db, 1).why;
            assert_eq!(why, format!("held: {shown}, {condition}"));
            assert!(why.chars().count() <= WHY_CHARS, "{why}");
        }
    }
}
