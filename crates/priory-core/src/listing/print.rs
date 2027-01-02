//! Rows as JSON, and the tab-separated listings that print them.

use crate::state;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, Params};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The rows of `query` as JSON objects keyed by column name.
pub(crate) fn rows(db: &Connection, query: &str, params: impl Params) -> rusqlite::Result<Value> {
    read(&mut db.prepare(query)?, params)
}

/// `rows`, with the statement kept in the connection's cache: for a fixed query that one read runs
/// many times, such as a pull request's for each stack of a runbook.
pub(crate) fn cached_rows(
    db: &Connection,
    query: &str,
    params: impl Params,
) -> rusqlite::Result<Value> {
    let mut statement = db.prepare_cached(query)?;
    read(&mut statement, params)
}

fn read(statement: &mut rusqlite::Statement<'_>, params: impl Params) -> rusqlite::Result<Value> {
    let names: Vec<String> = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let rows = statement
        .query_map(params, |row| {
            let mut object = Map::new();
            for (i, name) in names.iter().enumerate() {
                let value = match row.get_ref(i)? {
                    ValueRef::Null | ValueRef::Blob(_) => Value::Null,
                    ValueRef::Integer(n) => n.into(),
                    ValueRef::Real(x) => x.into(),
                    ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
                };
                object.insert(name.clone(), value);
            }
            Ok(Value::Object(object))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

/// The rows of `query` for `ids`, a JSON array it reads as `?1`, by each row's `id` column as JSON
/// text. The first row of an id wins.
pub(crate) fn by_id(
    db: &Connection,
    query: &str,
    ids: &[Value],
) -> rusqlite::Result<BTreeMap<String, Value>> {
    let mut by_id = BTreeMap::new();
    if ids.is_empty() {
        return Ok(by_id);
    }
    let Value::Array(rows) = rows(db, query, [Value::from(ids).to_string()])? else {
        return Ok(by_id);
    };
    for row in rows {
        by_id.entry(row["id"].to_string()).or_insert(row);
    }
    Ok(by_id)
}

/// Prints `columns` of each row tab-separated after a header: `-` for null, and each cell as
/// [`shown`] writes it.
pub fn print(columns: &[&str], rows: &Value) {
    state::emit(&columns.join("\t"));
    for row in rows.as_array().into_iter().flatten() {
        let cells: Vec<String> = columns
            .iter()
            .map(|column| match &row[*column] {
                Value::Null => "-".to_owned(),
                value => shown(value),
            })
            .collect();
        state::emit(&cells.join("\t"));
    }
}

/// `value` as a person reads it in a terminal: a string's text, any other value's JSON, each
/// through [`visible`].
pub fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => visible(text).into_owned(),
        value => visible(&value.to_string()).into_owned(),
    }
}

/// `text` through [`visible`] line by line, so its line breaks stay.
pub fn lines(text: &str) -> String {
    text.split('\n').map(visible).collect::<Vec<_>>().join("\n")
}

/// `text` with every character a terminal would act on written out: `\n` and `\t`, and `\u{1b}`
/// for the other C0 and C1 controls, DEL and the bidirectional controls, so stored text cannot
/// recolor, retitle or reorder what a person reads.
pub fn visible(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(control) {
        return text.into();
    }
    let mut written = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\n' => written.push_str("\\n"),
            '\t' => written.push_str("\\t"),
            c if control(c) => written.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => written.push(c),
        }
    }
    written.into()
}

/// Whether a terminal acts on `c`: a C0 or C1 control, DEL, or a bidirectional control.
fn control(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_writes_out_every_character_a_terminal_acts_on_and_borrows_plain_text() {
        assert!(matches!(
            visible("Plain, café"),
            std::borrow::Cow::Borrowed("Plain, café")
        ));
        assert_eq!(visible("a\nb\tc"), "a\\nb\\tc");
        assert_eq!(
            visible("\x1b[31m \x07\r\x7f \u{9b}2J \u{202e}\u{2066}\u{200f}\u{61c}"),
            r"\u{1b}[31m \u{7}\u{d}\u{7f} \u{9b}2J \u{202e}\u{2066}\u{200f}\u{61c}"
        );
    }

    proptest::proptest! {
        #[test]
        fn visible_leaves_no_control_or_bidirectional_character(
            chars in proptest::collection::vec(proptest::char::any(), 0..40),
        ) {
            let text: String = chars.into_iter().collect();
            let written = visible(&text);
            proptest::prop_assert!(
                !written.contains(control),
                "{written:?}"
            );
        }
    }
}
