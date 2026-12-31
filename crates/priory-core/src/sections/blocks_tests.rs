use super::*;
use crate::sections::parse;
use proptest::prelude::*;
use serde_json::{Value, json};

/// The result of parsing a report whose one section is `section`.
fn parsed(section: Value) -> Result<crate::sections::Report, String> {
    parse(
        &json!({
            "date": "2026-11-21", "since": "2026-11-20T00:00:00Z", "greeting": "hi",
            "headline": "Two fixes ship today", "line": "CI is green and two picks wait",
            "sections": [section],
        })
        .to_string(),
    )
}

fn refused(section: Value) -> String {
    match parsed(section) {
        Ok(_) => panic!("the section was accepted"),
        Err(why) => why.replace("the report is refused: ", ""),
    }
}

fn section(kind: &str, field: &str, block: Value) -> Value {
    json!({ "id": "b", "title": "Block", "kind": kind, field: block })
}

fn texts(count: usize, length: usize) -> Vec<String> {
    (0..count).map(|_| "x".repeat(length)).collect()
}

const BLOCKS: &str = r#"{"date":"2026-11-21","since":"2026-11-20T00:00:00Z","greeting":"hi","sections":[{"id":"n","title":"Numbers","kind":"stats","stats":[{"label":"Open PRs","value":41,"previous":35,"unit":"PRs","better":"down"}]},{"id":"c","title":"CI","kind":"chart","chart":{"form":"bars","labels":["Mon","Tue"],"values":[3,4.5],"previous":[2,6],"unit":"min","note":"Median run"}},{"id":"t","title":"Spend","kind":"table","table":{"columns":[{"title":"Repo"},{"title":"Cost","align":"right"}],"cells":[["web","$12"],["api","$3.50"]]}},{"id":"p","title":"Notes","kind":"prose","text":"**Ship** the cache.\nThen rest."}]}"#;

#[test]
fn every_block_of_a_valid_report_is_accepted_and_a_section_without_kind_reads_as_today() {
    assert!(parse(BLOCKS).is_ok());
    let rows = json!({ "id": "r", "title": "Rows", "rows": [{ "text": "x" }] });
    let report = parsed(rows).unwrap();
    assert_eq!(
        serde_json::to_value(&report.sections[0]).unwrap(),
        json!({ "id": "r", "title": "Rows", "count": null, "rows": [{
            "id": null, "key": null, "text": "x", "meta": null, "state": null, "owner": null,
            "time": null, "pick": null, "comments": []
        }] })
    );
}

#[test]
fn a_block_over_its_limit_is_refused_with_the_section_and_the_limit() {
    let stat = json!({ "label": "n", "value": 1 });
    let cases = [
        (
            section("stats", "stats", json!(vec![stat.clone(); STATS + 1])),
            "stats holds 1 to 8 numbers, not 9",
        ),
        (
            section("stats", "stats", json!([])),
            "stats holds 1 to 8 numbers, not 0",
        ),
        (
            section(
                "stats",
                "stats",
                json!([{ "label": "x".repeat(LABEL + 1), "value": 1 }]),
            ),
            "stat 1: label holds 81 characters, more than 80",
        ),
        (
            section(
                "chart",
                "chart",
                json!({ "form": "line", "labels": texts(POINTS + 1, 1), "values": vec![1; POINTS + 1] }),
            ),
            "chart holds 1 to 60 points, not 61",
        ),
        (
            section(
                "table",
                "table",
                json!({ "columns": vec![json!({ "title": "c" }); COLUMNS + 1], "cells": [] }),
            ),
            "table holds 1 to 12 columns, not 13",
        ),
        (
            section(
                "table",
                "table",
                json!({ "columns": vec![json!({ "title": "c" }); 10], "cells": vec![texts(10, 1); CELLS / 10 + 1] }),
            ),
            "table holds at most 2000 cells, not 2010",
        ),
        (
            section(
                "table",
                "table",
                json!({ "columns": [{ "title": "c" }], "cells": [[ "x".repeat(CELL + 1) ]] }),
            ),
            "cell holds 501 characters, more than 500",
        ),
        (
            section("prose", "text", json!("x".repeat(TEXT + 1))),
            "the block holds 20001 characters of text, more than 20000",
        ),
        (
            section(
                "table",
                "table",
                json!({ "columns": vec![json!({ "title": "c" }); 12], "cells": vec![texts(12, 40); 50] }),
            ),
            "the block holds 24012 characters of text, more than 20000",
        ),
    ];
    for (section, why) in cases {
        assert_eq!(refused(section), format!("section \"b\": {why}"));
    }
}

#[test]
fn values_of_another_length_than_the_labels_or_cells_of_another_than_the_columns_are_refused() {
    let chart = |values: Value, previous: Value| {
        section(
            "chart",
            "chart",
            json!({ "form": "bars", "labels": ["a", "b"], "values": values, "previous": previous }),
        )
    };
    assert_eq!(
        refused(chart(json!([1]), Value::Null)),
        r#"section "b": chart values holds 1 values for 2 labels"#
    );
    assert_eq!(
        refused(chart(json!([1, 2]), json!([1, 2, 3]))),
        r#"section "b": chart previous holds 3 values for 2 labels"#
    );
    let table = section(
        "table",
        "table",
        json!({ "columns": [{ "title": "a" }, { "title": "b" }], "cells": [["x"]] }),
    );
    assert_eq!(
        refused(table),
        r#"section "b": table row 1 holds 1 cells for 2 columns"#
    );
}

#[test]
fn a_value_that_is_not_finite_is_refused() {
    let mut report = parse(BLOCKS).unwrap();
    report.sections[1].chart.as_mut().unwrap().values[0] = f64::INFINITY;
    assert_eq!(
        check(&report.sections[1]).unwrap_err(),
        r#"section "c": inf is not a finite number"#
    );
    report.sections[0].stats.as_mut().unwrap()[0].previous = Some(f64::NAN);
    assert_eq!(
        check(&report.sections[0]).unwrap_err(),
        r#"section "n": stat 1: NaN is not a finite number"#
    );
    let huge = BLOCKS.replace(r#""value":41"#, r#""value":1e999"#);
    assert!(parse(&huge).is_err_and(|why| why.contains("number out of range")));
}

#[test]
fn an_unknown_kind_rows_in_a_block_or_a_block_field_out_of_its_kind_are_refused() {
    assert!(refused(section("pie", "text", json!("x"))).contains("unknown variant `pie`"));
    let mut written = section("prose", "text", json!("x"));
    written["rows"] = json!([{ "text": "stand-in" }, { "id": "r", "text": "mine" }]);
    assert_eq!(
        refused(written),
        r#"section "b": a prose section takes no row of its own; Priory fills its rows for older readers"#
    );
    assert_eq!(
        refused(json!({ "id": "b", "title": "t", "rows": [], "text": "x" })),
        r#"section "b": text needs a kind"#
    );
    let mut both = section("prose", "text", json!("x"));
    both["table"] = json!({ "columns": [{ "title": "a" }], "cells": [] });
    assert_eq!(
        refused(both),
        r#"section "b": a prose section takes no table"#
    );
    assert_eq!(
        refused(json!({ "id": "b", "title": "t", "kind": "chart" })),
        r#"section "b": a chart section needs chart"#
    );
}

#[test]
fn a_headline_too_long_is_refused() {
    let mut report: Value = serde_json::from_str(BLOCKS).unwrap();
    report["headline"] = json!("x".repeat(121));
    assert!(
        parse(&report.to_string())
            .is_err_and(|why| why.ends_with("headline holds 121 characters, more than 120"))
    );
}

#[test]
fn each_block_prints_as_text_and_stands_in_as_rows() {
    let report = parse(BLOCKS).unwrap();
    let printed: Vec<Vec<String>> = report
        .sections
        .iter()
        .map(|section| lines(section).unwrap())
        .collect();
    assert_eq!(
        printed,
        [
            vec!["Open PRs: 41 PRs (was 35 PRs)"],
            vec![
                "Mon: 3 min (was 2 min)",
                "Tue: 4.5 min (was 6 min)",
                "Median run"
            ],
            vec!["Repo   Cost", "web     $12", "api   $3.50"],
            vec!["**Ship** the cache.", "Then rest."],
        ]
    );
    let stood: Vec<Vec<String>> = report
        .sections
        .iter()
        .map(|section| stand_ins(section).into_iter().map(|row| row.text).collect())
        .collect();
    assert_eq!(
        stood,
        [
            vec!["Open PRs: 41 PRs (was 35 PRs)"],
            vec![
                "Mon: 3 min (was 2 min)",
                "Tue: 4.5 min (was 6 min)",
                "Median run"
            ],
            vec!["Repo · Cost", "web · $12", "api · $3.50"],
            vec!["**Ship** the cache.\nThen rest."],
        ]
    );
}

#[test]
fn a_table_cell_holds_a_number_kept_as_a_json_number_and_printed_as_written() {
    let grid = json!({ "columns": [{ "title": "Repo" }, { "title": "Open", "align": "right" }],
                        "cells": [["web", 41], ["api", 3.5], ["docs", "n/a"]] });
    let report = parsed(section("table", "table", grid)).unwrap();
    let table = &report.sections[0];

    let cells = &serde_json::to_value(table).unwrap()["table"]["cells"];
    assert_eq!(cells[0][1].as_f64(), Some(41.0));
    assert_eq!([&cells[1][1], &cells[2][1]], [&json!(3.5), &json!("n/a")]);
    assert_eq!(
        lines(table).unwrap(),
        ["Repo  Open", "web     41", "api    3.5", "docs   n/a"]
    );
    let stood: Vec<String> = stand_ins(table).into_iter().map(|row| row.text).collect();
    assert_eq!(
        stood,
        ["Repo · Open", "web · 41", "api · 3.5", "docs · n/a"]
    );
    let flag = json!({ "columns": [{ "title": "a" }], "cells": [[true]] });
    assert!(parsed(section("table", "table", flag)).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn a_report_of_blocks_mutated_anywhere_is_parsed_or_refused_without_panicking(
        at in 0..BLOCKS.len(),
        junk in prop_oneof!["\\PC{0,20}", "-?[0-9]{1,400}(e[0-9]{1,4})?", Just("null".to_owned())],
        cut in any::<bool>(),
    ) {
        let at = (0..=at).rev().find(|at| BLOCKS.is_char_boundary(*at)).unwrap();
        let text = match cut {
            true => BLOCKS[..at].to_owned(),
            false => format!("{}{junk}{}", &BLOCKS[..at], &BLOCKS[at..]),
        };
        if let Ok(report) = parse(&text) {
            for section in &report.sections {
                let _ = (lines(section), stand_ins(section));
            }
        }
    }
}

#[test]
fn a_block_read_back_with_its_stand_ins_is_accepted_as_written() {
    let mut report = parse(BLOCKS).unwrap();
    for section in &mut report.sections {
        section.rows = stand_ins(section);
    }
    let read_back = serde_json::to_string(&report).unwrap();
    let again = parse(&read_back).unwrap();
    for (section, before) in again.sections.iter().zip(&report.sections) {
        let texts = |rows: Vec<crate::sections::Row>| {
            rows.into_iter().map(|row| row.text).collect::<Vec<_>>()
        };
        assert_eq!(
            texts(stand_ins(section)),
            texts(stand_ins(before)),
            "{}",
            section.id
        );
    }
}

#[test]
fn a_long_table_stands_in_as_its_titles_its_first_rows_and_how_many_more() {
    let cells: Vec<Vec<String>> = (1..=25).map(|row| vec![format!("r{row}")]).collect();
    let table = section(
        "table",
        "table",
        json!({ "columns": [{ "title": "Repo" }], "cells": cells }),
    );
    let report = parsed(table).unwrap();
    let texts: Vec<String> = stand_ins(&report.sections[0])
        .into_iter()
        .map(|row| row.text)
        .collect();
    assert_eq!(texts.len(), 1 + STAND_INS + 1);
    assert_eq!(
        [&texts[0], &texts[20], &texts[21]],
        ["Repo", "r20", "5 more rows"]
    );
}
