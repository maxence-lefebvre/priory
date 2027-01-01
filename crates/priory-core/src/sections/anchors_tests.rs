use super::*;
use crate::sections::parse;
use serde_json::{Value, json};

fn report(sections: Value) -> Report {
    parse(
        &json!({
            "date": "2026-11-21", "since": "2026-11-20T00:00:00Z", "greeting": "Good morning",
            "headline": "Two fixes ship today", "sections": sections,
        })
        .to_string(),
    )
    .unwrap()
}

fn anchor(value: Value) -> Anchor {
    serde_json::from_value(value).unwrap()
}

fn stored(located: Located) -> Stored {
    Stored {
        kind: serde_json::to_value(located.kind)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned(),
        section: located.section,
        key: located.key,
        quote: located.quote,
        digest: located.digest,
        occurrence: located.occurrence,
    }
}

/// Where the part `named` in `before` is in `after`, by what a comment on it stores.
fn moved(before: Value, named: Value, after: Value) -> (Placed, Anchor) {
    let located = locate(&report(before), &anchor(named)).unwrap();
    placed(&report(after), &stored(located))
}

fn placed(report: &Report, stored: &Stored) -> (Placed, Anchor) {
    place(&serde_json::to_value(report).unwrap(), Some(report), stored)
}

fn stats(labels: &[(&str, f64)]) -> Value {
    let stats: Vec<Value> = labels
        .iter()
        .map(|(label, value)| json!({ "label": label, "value": value }))
        .collect();
    json!([{ "id": "n", "title": "Numbers", "kind": "stats", "stats": stats }])
}

fn prose(text: &str) -> Value {
    json!([{ "id": "p", "title": "Notes", "kind": "prose", "text": text }])
}

#[test]
fn each_kind_of_anchor_finds_its_part_and_quotes_it_as_report_show_prints_it() {
    let sections = json!([
        { "id": "r", "title": "Rows", "rows": [{ "id": "err-1", "key": "ERR-1", "text": "Release pauses" }, { "text": "No id here" }] },
        { "id": "n", "title": "Numbers", "kind": "stats", "stats": [{ "label": "Orders", "value": 41, "previous": 35 }] },
        { "id": "c", "title": "CI", "kind": "chart", "chart": { "form": "bars", "labels": ["Mon", "Tue"], "values": [3, 4], "unit": "min" } },
        { "id": "t", "title": "Spend", "kind": "table", "table": { "columns": [{ "title": "Repo" }, { "title": "Cost" }], "cells": [["web", "$12"], ["api", "$3"]] } },
        { "id": "p", "title": "Notes", "kind": "prose", "text": "First line\nstill first.\n\nSecond." },
    ]);
    let report = report(sections);
    let quoted = |named: Value| {
        let located = locate(&report, &anchor(named)).unwrap();
        (located.kind, located.key, located.quote)
    };
    let key = |key: &str| Some(key.to_owned());
    assert_eq!(
        quoted(json!({ "kind": "row", "row": "ERR-1" })),
        (Part::Row, key("err-1"), "Release pauses".into())
    );
    assert_eq!(
        quoted(json!({ "kind": "row", "section": "r", "index": 1 })),
        (Part::Row, key("1"), "No id here".into())
    );
    assert_eq!(
        quoted(json!({ "kind": "row", "section": "r", "index": 0 })),
        (Part::Row, key("err-1"), "Release pauses".into()),
        "a row with an id found by its place is stored by its id"
    );
    assert_eq!(
        quoted(json!({ "kind": "headline" })),
        (Part::Headline, None, "Two fixes ship today".into())
    );
    assert_eq!(
        quoted(json!({ "kind": "stat", "section": "n", "label": "Orders" })),
        (Part::Stat, key("Orders"), "Orders: 41 (was 35)".into())
    );
    assert_eq!(
        quoted(json!({ "kind": "chart", "section": "c", "label": "Tue" })),
        (Part::Chart, key("Tue"), "Tue: 4 min".into())
    );
    assert_eq!(
        quoted(json!({ "kind": "table", "section": "t", "index": 1 })),
        (Part::Table, key("1"), "api · $3".into())
    );
    assert_eq!(
        quoted(json!({ "kind": "prose", "section": "p", "index": 0 })),
        (Part::Prose, key("0"), "First line\nstill first.".into())
    );
}

#[test]
fn an_anchor_that_names_no_part_or_two_is_refused_naming_it() {
    let report = report(json!([
        { "id": "n", "title": "Numbers", "kind": "stats", "stats": [{ "label": "Orders", "value": 1 }, { "label": "Orders", "value": 2 }] },
        { "id": "p", "title": "Notes", "kind": "prose", "text": "One." },
    ]));
    let refused = |named: Value| locate(&report, &anchor(named)).unwrap_err();
    assert_eq!(
        refused(json!({ "kind": "stat", "section": "n", "label": "Orders" })),
        r#"section "n" has 2 stat parts labelled "Orders""#
    );
    assert_eq!(
        refused(json!({ "kind": "stat", "section": "n", "label": "Spend" })),
        r#"section "n" has no stat labelled "Spend""#
    );
    assert_eq!(
        refused(json!({ "kind": "prose", "section": "p", "index": 1 })),
        r#"section "p" has no prose 1: it holds 1"#
    );
    assert_eq!(
        refused(json!({ "kind": "table", "section": "p", "index": 0 })),
        r#"section "p" holds no table parts"#
    );
    assert_eq!(
        refused(json!({ "kind": "prose", "section": "x", "index": 0 })),
        r#"the report has no section "x""#
    );
    assert_eq!(
        refused(json!({ "kind": "headline", "label": "x" })),
        "a headline anchor takes no label"
    );
    assert_eq!(
        refused(json!({ "kind": "stat", "label": "Orders" })),
        "a stat anchor needs section"
    );
    assert_eq!(
        refused(json!({ "kind": "row", "row": "nope" })),
        "no report has the row nope"
    );
}

#[test]
fn a_thread_stays_on_its_part_when_it_moves_and_never_takes_the_part_now_in_its_place() {
    let number = json!({ "kind": "stat", "section": "n", "label": "Orders" });
    let (placed, anchor) = moved(
        stats(&[("Orders", 41.0)]),
        number,
        stats(&[("Spend", 9.0), ("Orders", 41.0)]),
    );
    assert_eq!(
        (placed, anchor.label.as_deref()),
        (Placed::Here, Some("Orders"))
    );

    let paragraph = json!({ "kind": "prose", "section": "p", "index": 0 });
    let (placed, anchor) = moved(
        prose("Ship it."),
        paragraph.clone(),
        prose("New first.\n\nShip it."),
    );
    assert_eq!((placed, anchor.index), (Placed::Here, Some(1)));

    let (placed, anchor) = moved(
        prose("Ship it."),
        paragraph,
        prose("New first.\n\nShip it now."),
    );
    assert_eq!(
        (placed, anchor.index),
        (Placed::Gone, Some(0)),
        "an edited paragraph is gone, never the new first one"
    );
}

#[test]
fn a_part_whose_text_changed_says_so_and_one_the_report_drops_is_gone() {
    let number = json!({ "kind": "stat", "section": "n", "label": "Orders" });
    let changed = moved(
        stats(&[("Orders", 41.0)]),
        number.clone(),
        stats(&[("Orders", 44.0)]),
    );
    assert_eq!(changed.0, Placed::Changed);
    let gone = moved(
        stats(&[("Orders", 41.0)]),
        number,
        stats(&[("Spend", 41.0)]),
    );
    assert_eq!(gone.0, Placed::Gone);

    let rows =
        |text: &str| json!([{ "id": "r", "title": "Rows", "rows": [{ "id": "a", "text": text }] }]);
    let row = json!({ "kind": "row", "row": "a" });
    assert_eq!(
        moved(rows("Old"), row.clone(), rows("New")).0,
        Placed::Changed
    );
    assert_eq!(moved(rows("Old"), row, json!([])).0, Placed::Gone);

    let headline = json!({ "kind": "headline" });
    let before = report(json!([]));
    let located = locate(&before, &anchor(headline)).unwrap();
    let mut after = report(json!([]));
    after.headline = Some("One fix ships".into());
    assert_eq!(placed(&after, &stored(located)).0, Placed::Changed);
}

#[test]
fn of_two_equal_paragraphs_the_thread_keeps_the_one_it_was_written_on() {
    let second = json!({ "kind": "prose", "section": "p", "index": 2 });
    let text = "Retry.\n\nOther.\n\nRetry.";
    let located = locate(&report(prose(text)), &anchor(second.clone())).unwrap();
    assert_eq!(located.occurrence, 1);
    let (placed, anchor) = moved(
        prose(text),
        second.clone(),
        prose(&format!("Intro.\n\n{text}")),
    );
    assert_eq!((placed, anchor.index), (Placed::Here, Some(3)));
    let (placed, _) = moved(prose(text), second, prose("Retry.\n\nOther."));
    assert_eq!(
        placed,
        Placed::Gone,
        "one equal paragraph left is the first, not this one"
    );
}

#[test]
fn a_long_part_is_quoted_up_to_its_limit() {
    let long = "é".repeat(QUOTE + 5);
    let located = locate(
        &report(prose(&long)),
        &anchor(json!({ "kind": "prose", "section": "p", "index": 0 })),
    )
    .unwrap();
    assert_eq!(located.quote, format!("{}…", "é".repeat(QUOTE)));
}
