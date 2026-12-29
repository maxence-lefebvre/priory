//! The tables a read used, so its kept body stands until one of them changes.

use rusqlite::Connection;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

/// The table whose value every kept body takes at the time it is served.
const REVISION: &str = "revision";

/// The table of the counts themselves, which a counted write reads as it adds one.
const COUNTS: &str = "table_revisions";

/// The tables a kept read used, each at its count of changes before the read began.
#[derive(Debug, PartialEq)]
pub(crate) struct Used {
    schema: i64,
    counts: Vec<(String, Option<i64>)>,
}

/// Each counted table's changes, the revision and the schema's version, from one statement and so
/// from one snapshot.
#[derive(Clone)]
pub(crate) struct Marks {
    pub(crate) revision: i64,
    schema: i64,
    counts: HashMap<String, i64>,
}

impl Marks {
    pub(crate) fn read(db: &Connection) -> rusqlite::Result<Marks> {
        let mut marks = Marks {
            revision: 0,
            schema: 0,
            counts: HashMap::new(),
        };
        let mut statement = db.prepare_cached(
            "SELECT 0, name, value FROM table_revisions
             UNION ALL SELECT 1, NULL, value FROM revision
             UNION ALL SELECT 2, NULL, schema_version FROM pragma_schema_version",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let value: i64 = row.get(2)?;
            match row.get::<_, i64>(0)? {
                0 => {
                    marks.counts.insert(row.get(1)?, value);
                }
                1 => marks.revision = value,
                _ => marks.schema = value,
            }
        }
        Ok(marks)
    }

    /// Whether no table of `used` changed since, nor the schema.
    pub(crate) fn stand(&self, used: &Used) -> bool {
        used.schema == self.schema
            && used
                .counts
                .iter()
                .all(|(table, count)| self.counts.get(table) == count.as_ref())
    }

    /// `tables` at these marks, or none when one of them counts no changes: a write to it would
    /// leave a kept body standing.
    pub(crate) fn used(
        &self,
        db: &Connection,
        tables: &BTreeSet<String>,
    ) -> rusqlite::Result<Option<Used>> {
        let catalog = Catalog::read(db)?;
        let mut counts = Vec::new();
        for table in tables {
            if [REVISION, COUNTS].contains(&table.as_str())
                || catalog.views.contains(table)
                || unstored(table, &catalog)
            {
                continue;
            }
            if !catalog.counted.contains(table) {
                return Ok(None);
            }
            counts.push((table.clone(), self.counts.get(table).copied()));
        }
        Ok(Some(Used {
            schema: self.schema,
            counts,
        }))
    }
}

/// The tables of `tables` that count no changes, which keep a read from standing.
pub(crate) fn uncounted(
    db: &Connection,
    tables: &BTreeSet<String>,
) -> rusqlite::Result<Vec<String>> {
    let catalog = Catalog::read(db)?;
    Ok(tables
        .iter()
        .filter(|table| {
            ![REVISION, COUNTS].contains(&table.as_str())
                && !catalog.views.contains(*table)
                && !unstored(table, &catalog)
                && !catalog.counted.contains(*table)
        })
        .cloned()
        .collect())
}

/// Whether `name` holds no rows of the state: a table-valued function, or the schema itself,
/// whose version the marks hold.
fn unstored(name: &str, catalog: &Catalog) -> bool {
    !catalog.tables.contains(name)
        && (matches!(
            name,
            "json_each" | "json_tree" | "sqlite_master" | "sqlite_schema"
        ) || name.starts_with("pragma_"))
}

/// The schema's tables, its views, whose own tables a read reports too, and the tables whose
/// three triggers count each change in `table_revisions`.
pub(crate) struct Catalog {
    pub(crate) tables: BTreeSet<String>,
    pub(crate) views: BTreeSet<String>,
    pub(crate) counted: BTreeSet<String>,
}

impl Catalog {
    pub(crate) fn read(db: &Connection) -> rusqlite::Result<Catalog> {
        let (mut tables, mut views) = (BTreeSet::new(), BTreeSet::new());
        let mut triggers = BTreeSet::new();
        let mut statement = db.prepare_cached(
            "SELECT type, name, tbl_name FROM sqlite_master
             WHERE type IN ('table', 'view')
               OR type = 'trigger' AND sql LIKE '%INSERT INTO table_revisions VALUES%'",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (kind, name, table): (String, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            match kind.as_str() {
                "table" => {
                    tables.insert(name);
                }
                "view" => {
                    views.insert(name);
                }
                _ => {
                    triggers.insert((table, name));
                }
            }
        }
        let counted = triggers
            .iter()
            .filter(|(table, name)| name == &format!("count_{table}_insert"))
            .map(|(table, _)| table.clone())
            .filter(|table| {
                ["update", "delete"].iter().all(|event| {
                    triggers.contains(&(table.clone(), format!("count_{table}_{event}")))
                })
            })
            .collect();
        Ok(Catalog {
            tables,
            views,
            counted,
        })
    }
}

/// Takes the authorizer off its connection, even when the read panics.
struct Unwatched<'a>(&'a Connection);

impl Drop for Unwatched<'_> {
    fn drop(&mut self) {
        let _ = self
            .0
            .authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
    }
}

/// What `read` returns, with every table its statements read on `db`, or none when the
/// authorizer could not watch them.
pub(crate) fn recorded<T>(
    db: &Connection,
    read: impl FnOnce() -> T,
) -> (T, Option<BTreeSet<String>>) {
    let recording = Recording::start(db);
    let watched = Unwatched(db);
    let value = read();
    drop(watched);
    (value, recording.tables())
}

/// The tables the statements on a connection read since `start`, until `finish`. Unlike
/// `recorded`, it borrows no connection meanwhile, so the reads can write.
pub(crate) struct Recording {
    seen: Arc<Mutex<BTreeSet<String>>>,
    watching: bool,
}

impl Recording {
    pub(crate) fn start(db: &Connection) -> Recording {
        let seen = Arc::new(Mutex::new(BTreeSet::new()));
        let tables = Arc::clone(&seen);
        // SQLite asks the authorizer as it prepares, so a statement kept prepared would go unseen.
        db.flush_prepared_statement_cache();
        let watching = db.authorizer(Some(move |context: AuthContext<'_>| {
            if let AuthAction::Read { table_name, .. } = context.action {
                let mut tables = tables.lock().unwrap_or_else(PoisonError::into_inner);
                if !tables.contains(table_name) {
                    tables.insert(table_name.to_owned());
                }
            }
            Authorization::Allow
        }));
        Recording {
            seen,
            watching: watching.is_ok(),
        }
    }

    /// Takes the authorizer off `db`, and returns the tables read, or none when it could not
    /// watch them.
    pub(crate) fn finish(self, db: &Connection) -> Option<BTreeSet<String>> {
        drop(Unwatched(db));
        self.tables()
    }

    fn tables(self) -> Option<BTreeSet<String>> {
        let tables = std::mem::take(&mut *self.seen.lock().unwrap_or_else(PoisonError::into_inner));
        self.watching.then_some(tables)
    }
}
