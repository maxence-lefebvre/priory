//! What an item was made at: the viewport, the colour scheme and the item it replaces, so a page
//! can show a before beside its after. A `record` command declares them in a `<name>.shot` file
//! beside the item; an agent passes them to `priory evidence add`.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

/// The suffix of the file that declares an item's shot, as `login.png.shot`.
pub(super) const SHOT_FILE: &str = ".shot";
/// The most bytes a `.shot` file may hold.
const SHOT_BYTES: u64 = 1024;
/// The largest width or height of a viewport, in pixels.
const SIDE: u32 = 10_000;

/// The screen an item was made on, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

/// The item another replaces: in a `.shot` file, another file of the same `record` run by its
/// name, or an item of the task by its id.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum Replaces {
    Item(i64),
    File(String),
}

/// A `.shot` file.
#[derive(Debug, Clone, PartialEq, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Declared {
    #[serde(default)]
    pub(super) viewport: Option<Viewport>,
    #[serde(default)]
    pub(super) scheme: Option<String>,
    #[serde(default)]
    pub(super) replaces: Option<Replaces>,
}

/// A shot to store, with the item it replaces resolved to an id.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Shot<'a> {
    pub(super) viewport: Option<Viewport>,
    pub(super) scheme: Option<&'a str>,
    pub(super) replaces: Option<i64>,
}

/// Why `viewport` and `scheme` are refused, if they are.
pub(super) fn refused(viewport: Option<Viewport>, scheme: Option<&str>) -> Option<String> {
    if let Some(Viewport { width, height }) = viewport
        && (!(1..=SIDE).contains(&width) || !(1..=SIDE).contains(&height))
    {
        return Some(format!(
            "the viewport {width}x{height} is not 1 to {SIDE} pixels a side"
        ));
    }
    match scheme {
        Some("light" | "dark") | None => None,
        Some(other) => Some(format!("the scheme {other:?} is not light or dark")),
    }
}

/// The `.shot` file at `path`, none when there is no such file, or why it is refused.
pub(super) fn read(path: &std::path::Path) -> Result<Option<Declared>, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(why.to_string()),
    };
    if !meta.is_file() || meta.len() > SHOT_BYTES {
        return Err(format!(
            "its {SHOT_FILE} file is not a file of at most {SHOT_BYTES} bytes"
        ));
    }
    let text = std::fs::read(path).map_err(|why| why.to_string())?;
    let declared: Declared = serde_json::from_slice(&text)
        .map_err(|why| format!("its {SHOT_FILE} file does not parse: {why}"))?;
    match refused(declared.viewport, declared.scheme.as_deref()) {
        Some(why) => Err(why),
        None => Ok(Some(declared)),
    }
}

/// Why item `id` cannot be the one an item of `kind` in task `task` replaces, if it cannot.
pub(super) fn not_replaced(
    db: &Connection,
    task: i64,
    kind: &str,
    id: i64,
) -> rusqlite::Result<Option<String>> {
    let found: Option<String> = db
        .query_row(
            "SELECT kind FROM evidence WHERE id = ?1 AND task = ?2",
            params![id, task],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match found {
        None => Some(format!("task {task} has no item {id} to replace")),
        Some(found) if found != kind => Some(format!("item {id} is a {found}, not a {kind}")),
        Some(_) => None,
    })
}

/// Why item `replacing` cannot replace item `replaced`, when what `replaced` replaces leads back
/// to `replacing`: two pictures that name each other would each hide the other.
pub(super) fn looped(
    db: &Connection,
    replacing: i64,
    replaced: i64,
) -> rusqlite::Result<Option<String>> {
    let looped: bool = db.query_row(
        "WITH RECURSIVE chain(id) AS (
           SELECT ?2 UNION
           SELECT shots.replaces FROM evidence_shots AS shots JOIN chain ON shots.evidence = chain.id
           WHERE shots.replaces IS NOT NULL)
         SELECT EXISTS (SELECT 1 FROM chain WHERE id = ?1)",
        params![replacing, replaced],
        |row| row.get(0),
    )?;
    Ok(looped.then(|| format!("item {replaced} already replaces item {replacing}, in a loop")))
}

/// Stores `shot` for item `evidence`, when it says anything.
pub(super) fn store(tx: &Transaction, evidence: i64, shot: &Shot) -> rusqlite::Result<()> {
    if *shot == Shot::default() {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO evidence_shots (evidence, width, height, scheme, replaces)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            evidence,
            shot.viewport.map(|viewport| viewport.width),
            shot.viewport.map(|viewport| viewport.height),
            shot.scheme,
            shot.replaces
        ],
    )
    .map(drop)
}

/// The columns `items` reads beside an item's own, from a join on `evidence_shots`.
pub(super) const COLUMNS: &str = "evidence_shots.width AS shot_width,
  evidence_shots.height AS shot_height, evidence_shots.scheme, evidence_shots.replaces AS before";

/// Folds the item's read width and height into `viewport`.
pub(super) fn shown(item: &mut Value) {
    let Some(item) = item.as_object_mut() else {
        return;
    };
    let width = item.remove("shot_width").unwrap_or(Value::Null);
    let height = item.remove("shot_height").unwrap_or(Value::Null);
    let viewport = match (width.as_u64(), height.as_u64()) {
        (Some(width), Some(height)) => serde_json::json!({ "width": width, "height": height }),
        _ => Value::Null,
    };
    item.insert("viewport".to_owned(), viewport);
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_shot_names_a_viewport_a_scheme_and_what_it_replaces() {
        let declared: Declared = serde_json::from_str(
            r#"{"viewport": {"width": 390, "height": 844}, "scheme": "dark", "replaces": "before.png"}"#,
        )
        .unwrap();
        assert_eq!(
            declared.viewport,
            Some(Viewport {
                width: 390,
                height: 844
            })
        );
        assert_eq!(
            declared.replaces,
            Some(Replaces::File("before.png".to_owned()))
        );
        let by_id: Declared = serde_json::from_str(r#"{"replaces": 7}"#).unwrap();
        assert_eq!(by_id.replaces, Some(Replaces::Item(7)));
        assert!(serde_json::from_str::<Declared>(r#"{"zoom": 2}"#).is_err());
        assert!(
            refused(
                Some(Viewport {
                    width: 0,
                    height: 9
                }),
                None
            )
            .is_some()
        );
        assert!(refused(None, Some("sepia")).is_some());
        assert!(
            refused(
                Some(Viewport {
                    width: 1440,
                    height: 900
                }),
                Some("light")
            )
            .is_none()
        );
    }

    proptest! {
        #[test]
        fn any_shot_text_parses_or_is_refused(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
            if let Ok(declared) = serde_json::from_slice::<Declared>(&bytes) {
                let _ = refused(declared.viewport, declared.scheme.as_deref());
            }
        }
    }
}
