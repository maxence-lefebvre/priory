//! A section's block: numbers, a chart, a table or prose in place of rows, its limits, the text
//! `priory report show` prints for it, and the rows that stand in for it for an older reader.

use super::{Row, Section};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Most numbers in a stats block: more no longer read as a few key numbers on a phone.
pub const STATS: usize = 8;
/// Most points in a chart: 60 bars of at least 4 px fit a 390 px phone.
pub const POINTS: usize = 60;
/// Most columns in a table: more scroll sideways on a phone.
pub const COLUMNS: usize = 12;
/// Most cells in a table, which keeps a report of several tables well under a post's 512 KB.
pub const CELLS: usize = 2_000;
/// Most characters in a table cell.
pub const CELL: usize = 500;
/// Most characters of text in one block, its labels, units, note, titles, cells or prose
/// together: about four pages. With its stand-in rows such a block stays well under a post's 512 KB.
pub const TEXT: usize = 20_000;
/// Most of a table's rows that stand in for it, after the titles' row.
pub const STAND_INS: usize = 20;
/// Most characters in a stat's label or a column's title.
pub const LABEL: usize = 80;
/// Most characters in a chart's label, which sits under one bar.
pub const POINT_LABEL: usize = 40;
/// Most characters in a unit.
pub const UNIT: usize = 16;
/// Most characters in a chart's note.
pub const NOTE: usize = 280;

/// What a section holds in place of rows.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A few numbers, in `stats`.
    Stats,
    /// Bars or a line, in `chart`.
    Chart,
    /// Columns and rows of cells, each text or a number, in `table`.
    Table,
    /// Markdown, in `text`.
    Prose,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Stats => "stats",
            Kind::Chart => "chart",
            Kind::Table => "table",
            Kind::Prose => "prose",
        }
    }
}

/// One number of a stats block.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stat {
    pub label: String,
    pub value: f64,
    /// The value in the last report, or null when there is none.
    #[serde(default)]
    pub previous: Option<f64>,
    /// Such as `%` or `PRs`.
    #[serde(default)]
    pub unit: Option<String>,
    /// Which direction of change is good: null when neither is.
    #[serde(default)]
    pub better: Option<Better>,
}

/// Which direction of a number's change is good.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Better {
    Up,
    Down,
}

/// A chart's data: one value per label, never a picture or markup.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chart {
    pub form: Form,
    pub labels: Vec<String>,
    /// One per label.
    pub values: Vec<f64>,
    /// The last report's values, one per label, or null when there is none.
    #[serde(default)]
    pub previous: Option<Vec<f64>>,
    #[serde(default)]
    pub unit: Option<String>,
    /// One line under the chart, such as what a value counts.
    #[serde(default)]
    pub note: Option<String>,
}

/// How a chart draws its values.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    Bars,
    Line,
}

/// A table of cells, each text or a number.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub columns: Vec<Column>,
    /// Rows of cells, one cell per column.
    pub cells: Vec<Vec<Cell>>,
}

/// A table's cell: a number, kept as a JSON number, or text.
#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(untagged)]
pub enum Cell {
    Number(f64),
    Text(String),
}

impl Cell {
    fn text(&self) -> Option<&String> {
        match self {
            Cell::Text(text) => Some(text),
            Cell::Number(_) => None,
        }
    }
}

/// A number prints as Rust prints it, such as `41` or `3.5`.
impl std::fmt::Display for Cell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Cell::Number(number) => write!(f, "{number}"),
            Cell::Text(text) => f.write_str(text),
        }
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub title: String,
    /// `left` when unset.
    #[serde(default)]
    pub align: Option<Align>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    Right,
    Center,
}

/// Why `section`'s block, or its lack of one, is refused.
pub(super) fn check(section: &Section) -> Result<(), String> {
    let at = |why: String| format!("section {:?}: {why}", section.id);
    let held = [
        ("stats", section.stats.is_some()),
        ("chart", section.chart.is_some()),
        ("table", section.table.is_some()),
        ("text", section.text.is_some()),
    ];
    let Some(kind) = section.kind else {
        return match held.iter().find(|(_, set)| *set) {
            Some((field, _)) => Err(at(format!("{field} needs a kind"))),
            None => Ok(()),
        };
    };
    let own = match kind {
        Kind::Prose => "text",
        kind => kind.name(),
    };
    if let Some((field, _)) = held.iter().find(|(field, set)| *set && *field != own) {
        return Err(at(format!("a {} section takes no {field}", kind.name())));
    }
    if !section.rows.iter().all(Row::stands_in) {
        return Err(at(format!(
            "a {} section takes no row of its own; Priory fills its rows for older readers",
            kind.name()
        )));
    }
    let missing = || at(format!("a {} section needs {own}", kind.name()));
    match kind {
        Kind::Stats => stats(section.stats.as_deref().ok_or_else(missing)?),
        Kind::Chart => chart(section.chart.as_ref().ok_or_else(missing)?),
        Kind::Table => table(section.table.as_ref().ok_or_else(missing)?),
        Kind::Prose => section.text.as_ref().map(|_| ()).ok_or_else(missing),
    }
    .map_err(at)?;
    let text = characters(section);
    match text > TEXT {
        true => Err(at(format!(
            "the block holds {text} characters of text, more than {TEXT}"
        ))),
        false => Ok(()),
    }
}

/// The characters of every text of `section`'s block.
fn characters(section: &Section) -> usize {
    let count = |text: &String| text.chars().count();
    let stats = section.stats.iter().flatten();
    let stats = stats.flat_map(|stat| std::iter::once(&stat.label).chain(&stat.unit));
    let chart = section.chart.iter();
    let chart = chart.flat_map(|chart| chart.labels.iter().chain(&chart.unit).chain(&chart.note));
    let table = section.table.iter().flat_map(|table| {
        let titles = table.columns.iter().map(|column| &column.title);
        titles.chain(table.cells.iter().flatten().filter_map(Cell::text))
    });
    stats
        .chain(chart)
        .chain(table)
        .chain(&section.text)
        .map(count)
        .sum()
}

fn stats(stats: &[Stat]) -> Result<(), String> {
    if stats.is_empty() || stats.len() > STATS {
        return Err(format!(
            "stats holds 1 to {STATS} numbers, not {}",
            stats.len()
        ));
    }
    for (at, stat) in stats.iter().enumerate() {
        let at = |why: String| format!("stat {}: {why}", at + 1);
        most("label", &stat.label, LABEL).map_err(at)?;
        unit(&stat.unit).map_err(at)?;
        finite(stat.value).map_err(at)?;
        stat.previous.map(finite).transpose().map_err(at)?;
    }
    Ok(())
}

fn chart(chart: &Chart) -> Result<(), String> {
    let points = chart.labels.len();
    if points == 0 || points > POINTS {
        return Err(format!("chart holds 1 to {POINTS} points, not {points}"));
    }
    for label in &chart.labels {
        most("chart label", label, POINT_LABEL)?;
    }
    for (name, values) in [
        ("values", Some(&chart.values)),
        ("previous", chart.previous.as_ref()),
    ] {
        let Some(values) = values else { continue };
        if values.len() != points {
            return Err(format!(
                "chart {name} holds {} values for {points} labels",
                values.len()
            ));
        }
        values.iter().try_for_each(|value| finite(*value))?;
    }
    unit(&chart.unit)?;
    chart
        .note
        .as_deref()
        .map(|note| most("note", note, NOTE))
        .transpose()
        .map(drop)
}

fn table(table: &Table) -> Result<(), String> {
    let columns = table.columns.len();
    if columns == 0 || columns > COLUMNS {
        return Err(format!("table holds 1 to {COLUMNS} columns, not {columns}"));
    }
    for column in &table.columns {
        most("column title", &column.title, LABEL)?;
    }
    let cells: usize = table.cells.iter().map(Vec::len).sum();
    if cells > CELLS {
        return Err(format!("table holds at most {CELLS} cells, not {cells}"));
    }
    for (at, row) in table.cells.iter().enumerate() {
        if row.len() != columns {
            return Err(format!(
                "table row {} holds {} cells for {columns} columns",
                at + 1,
                row.len()
            ));
        }
        for cell in row {
            match cell {
                Cell::Text(text) => most("cell", text, CELL)?,
                Cell::Number(number) => finite(*number)?,
            }
        }
    }
    Ok(())
}

fn finite(value: f64) -> Result<(), String> {
    match value.is_finite() {
        true => Ok(()),
        false => Err(format!("{value} is not a finite number")),
    }
}

fn unit(unit: &Option<String>) -> Result<(), String> {
    unit.as_deref()
        .map(|unit| most("unit", unit, UNIT))
        .transpose()
        .map(drop)
}

pub(super) fn most(what: &str, text: &str, limit: usize) -> Result<(), String> {
    let length = text.chars().count();
    match length > limit {
        true => Err(format!(
            "{what} holds {length} characters, more than {limit}"
        )),
        false => Ok(()),
    }
}

/// The lines `priory report show` prints for `section`'s block: none for a section of rows.
pub fn lines(section: &Section) -> Option<Vec<String>> {
    Some(match section.kind? {
        Kind::Stats => section.stats.iter().flatten().map(stat).collect(),
        Kind::Chart => {
            let chart = section.chart.as_ref()?;
            points(chart).chain(chart.note.clone()).collect()
        }
        Kind::Table => grid(section.table.as_ref()?),
        Kind::Prose => section
            .text
            .as_deref()?
            .lines()
            .map(str::to_owned)
            .collect(),
    })
}

/// The rows that stand in for `section`'s block for a reader that knows no `kind`.
pub(super) fn stand_ins(section: &Section) -> Vec<Row> {
    let texts: Vec<String> = match section.kind {
        None => return Vec::new(),
        Some(Kind::Table) => section.table.iter().flat_map(table_stand_ins).collect(),
        Some(Kind::Prose) => section.text.clone().into_iter().collect(),
        Some(_) => lines(section).unwrap_or_default(),
    };
    texts.into_iter().map(Row::stand_in).collect()
}

/// The titles' row, the first rows of cells, and how many more rows the table holds.
fn table_stand_ins(table: &Table) -> Vec<String> {
    let titles: Vec<&str> = table
        .columns
        .iter()
        .map(|column| column.title.as_str())
        .collect();
    let rows = table.cells.iter().take(STAND_INS).map(|cells| {
        let cells: Vec<String> = cells.iter().map(Cell::to_string).collect();
        cells.join(" · ")
    });
    let more = match table.cells.len().saturating_sub(STAND_INS) {
        0 => None,
        1 => Some("1 more row".to_owned()),
        more => Some(format!("{more} more rows")),
    };
    std::iter::once(titles.join(" · "))
        .chain(rows)
        .chain(more)
        .collect()
}

fn stat(stat: &Stat) -> String {
    let value = amount(stat.value, &stat.unit);
    match stat.previous {
        Some(previous) => format!(
            "{}: {value} (was {})",
            stat.label,
            amount(previous, &stat.unit)
        ),
        None => format!("{}: {value}", stat.label),
    }
}

fn points(chart: &Chart) -> impl Iterator<Item = String> + '_ {
    let values = chart.labels.iter().zip(&chart.values).enumerate();
    values.map(|(at, (label, value))| {
        let value = amount(*value, &chart.unit);
        match chart
            .previous
            .as_ref()
            .and_then(|previous| previous.get(at))
        {
            Some(previous) => format!("{label}: {value} (was {})", amount(*previous, &chart.unit)),
            None => format!("{label}: {value}"),
        }
    })
}

fn amount(value: f64, unit: &Option<String>) -> String {
    match unit.as_deref() {
        None | Some("") => format!("{value}"),
        Some(unit) if unit.starts_with(char::is_alphanumeric) => format!("{value} {unit}"),
        Some(unit) => format!("{value}{unit}"),
    }
}

/// `table` as lines of columns padded to their widest cell, the titles first.
fn grid(table: &Table) -> Vec<String> {
    let titles = table
        .columns
        .iter()
        .map(|column| column.title.clone())
        .collect();
    let cells = table
        .cells
        .iter()
        .map(|row| row.iter().map(Cell::to_string).collect());
    let rows: Vec<Vec<String>> = std::iter::once(titles).chain(cells).collect();
    let widths: Vec<usize> = (0..table.columns.len())
        .map(|at| {
            rows.iter()
                .filter_map(|row| row.get(at))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    rows.iter()
        .map(|row| {
            let cells = row.iter().zip(&table.columns).zip(&widths);
            let padded: Vec<String> = cells
                .map(
                    |((cell, column), width)| match column.align.unwrap_or(Align::Left) {
                        Align::Left => format!("{cell:<width$}"),
                        Align::Right => format!("{cell:>width$}"),
                        Align::Center => format!("{cell:^width$}"),
                    },
                )
                .collect();
            padded.join("  ").trim_end().to_owned()
        })
        .collect()
}

#[cfg(test)]
#[path = "blocks_tests.rs"]
mod tests;
