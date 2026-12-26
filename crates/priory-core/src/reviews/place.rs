//! Where a comment on lines sits in the pull request's diff now: GitHub takes a comment only on a
//! line its diff shows, and a push may move or remove the lines it was written on.

use super::Side;
use std::collections::BTreeMap;

/// The lines of one file that the diff shows, each by its side and number.
#[derive(Default)]
pub(super) struct Shown {
    lines: BTreeMap<(u8, i64), String>,
}

impl Shown {
    /// The lines of `hunks`, as `GET /api/tasks/{id}/diff` lists them.
    pub(super) fn of(hunks: &serde_json::Value) -> Shown {
        let mut shown = Shown::default();
        for line in hunks
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|hunk| hunk["lines"].as_array().into_iter().flatten())
        {
            let text = line["text"].as_str().unwrap_or_default().to_owned();
            if let Some(new) = line["new"].as_i64() {
                shown.lines.insert((1, new), text.clone());
            }
            if let Some(old) = line["old"].as_i64() {
                shown.lines.insert((0, old), text);
            }
        }
        shown
    }

    fn text(&self, side: Side, line: i64) -> Option<&str> {
        let side = u8::from(side == Side::Right);
        self.lines.get(&(side, line)).map(String::as_str)
    }

    fn numbers(&self, side: Side) -> impl Iterator<Item = i64> + '_ {
        let side = u8::from(side == Side::Right);
        self.lines
            .range((side, i64::MIN)..=(side, i64::MAX))
            .map(|((_, line), _)| *line)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Placed {
    /// Still on its lines, which the diff shows.
    Same { first: i64, last: i64 },
    /// Its quoted lines now read at `first` to `last`, the only place they do.
    Moved { first: i64, last: i64 },
    /// Written at this head, on lines the diff does not show.
    Outside,
    /// Written at an older head, and its lines read nowhere in the diff now.
    Older,
}

impl Placed {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Placed::Same { .. } => "same",
            Placed::Moved { .. } => "moved",
            Placed::Outside => "outside",
            Placed::Older => "older",
        }
    }

    pub(crate) fn lines(&self) -> Option<(i64, i64)> {
        match self {
            Placed::Same { first, last } | Placed::Moved { first, last } => Some((*first, *last)),
            Placed::Outside | Placed::Older => None,
        }
    }
}

/// Where lines `first` to `last` on `side`, which read `quote` at the head they were written on,
/// sit in `shown`. `current` says that head is the diff's.
pub(super) fn place(
    side: Side,
    first: i64,
    last: i64,
    quote: &str,
    current: bool,
    shown: &Shown,
) -> Placed {
    let span = last - first;
    let all_shown = (first..=last).all(|line| shown.text(side, line).is_some());
    if current {
        return match all_shown {
            true => Placed::Same { first, last },
            false => Placed::Outside,
        };
    }
    let quoted: Vec<&str> = quote.split('\n').collect();
    if quoted.len() as i64 != span + 1 {
        return Placed::Older;
    }
    let reads = |at: i64| {
        quoted
            .iter()
            .zip(at..)
            .all(|(text, line)| shown.text(side, line) == Some(text))
    };
    if reads(first) {
        return Placed::Same { first, last };
    }
    let mut found = shown.numbers(side).filter(|at| reads(*at));
    match (found.next(), found.next()) {
        (Some(at), None) => Placed::Moved {
            first: at,
            last: at + span,
        },
        _ => Placed::Older,
    }
}

/// The pull request's diff now: its head, and the shown lines of the files asked for.
pub(super) struct Diff {
    pub(super) head: String,
    read: Result<BTreeMap<String, Shown>, String>,
}

impl Diff {
    /// Task `task`'s diff at its current commits with the shown lines of `paths`, read with one
    /// git call, or why it has none to read now.
    pub(super) fn now(
        db: &rusqlite::Connection,
        home: &std::path::Path,
        task: i64,
        paths: &[&str],
    ) -> rusqlite::Result<Result<Diff, String>> {
        let located = match crate::diff::locate(db, home, task)? {
            Some(located) => located,
            None => return Ok(Err(format!("there is no task {task}"))),
        };
        let listed = match crate::diff::files(located.clone(), None, None) {
            Ok(listed) => listed,
            Err((_, why)) => return Ok(Err(why)),
        };
        let (Some(base), Some(head)) = (listed["base"].as_str(), listed["head"].as_str()) else {
            let reason = listed["reason"].as_str().unwrap_or("the diff is not ready");
            return Ok(Err(reason.to_owned()));
        };
        let read = match paths.is_empty() {
            true => Ok(BTreeMap::new()),
            false => crate::diff::shown(located, base, head, paths)
                .map(|shown| {
                    let shown = shown.iter();
                    shown
                        .map(|(path, hunks)| (path.clone(), Shown::of(hunks)))
                        .collect()
                })
                .map_err(|(_, why)| why),
        };
        Ok(Ok(Diff {
            head: head.to_owned(),
            read,
        }))
    }

    /// The lines the diff shows of `path`: none for a file it does not change.
    pub(super) fn shown(&self, path: &str) -> Result<&Shown, String> {
        static NONE: std::sync::LazyLock<Shown> = std::sync::LazyLock::new(Shown::default);
        match &self.read {
            Ok(read) => Ok(read.get(path).unwrap_or(&NONE)),
            Err(why) => Err(why.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A hunk of new lines `from`, reading `texts`, as context lines on both sides.
    fn hunk(from: i64, texts: &[&str]) -> Shown {
        let lines: Vec<_> = texts
            .iter()
            .zip(from..)
            .map(
                |(text, line)| json!({ "kind": "context", "old": line, "new": line, "text": text }),
            )
            .collect();
        Shown::of(&json!([{ "lines": lines }]))
    }

    #[test]
    fn a_comment_at_the_current_head_stays_on_shown_lines_and_goes_outside_on_others() {
        let shown = hunk(10, &["a", "b", "c"]);
        assert_eq!(
            place(Side::Right, 10, 11, "a\nb", true, &shown),
            Placed::Same {
                first: 10,
                last: 11
            }
        );
        assert_eq!(
            place(Side::Right, 12, 13, "c\nd", true, &shown),
            Placed::Outside
        );
    }

    #[test]
    fn a_comment_from_an_older_head_follows_its_quote_once_and_is_older_otherwise() {
        let moved = hunk(20, &["x", "a", "b"]);
        assert_eq!(
            place(Side::Right, 10, 11, "a\nb", false, &moved),
            Placed::Moved {
                first: 21,
                last: 22
            }
        );
        let twice = hunk(20, &["a", "a"]);
        assert_eq!(place(Side::Right, 3, 3, "a", false, &twice), Placed::Older);
        let gone = hunk(20, &["x"]);
        assert_eq!(place(Side::Right, 10, 10, "a", false, &gone), Placed::Older);
    }

    proptest::proptest! {
        #[test]
        fn a_placed_comment_lands_only_on_lines_the_diff_shows(
            from in 1i64..30, texts in proptest::collection::vec("[ab]", 0..12),
            first in -2i64..40, span in 0i64..4, quote in "[ab\n]{0,8}", current: bool,
        ) {
            let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
            let shown = hunk(from, &texts);
            if let Some((first, last)) = place(Side::Right, first, first + span, &quote, current, &shown).lines() {
                proptest::prop_assert!((first..=last).all(|line| shown.text(Side::Right, line).is_some()));
            }
        }
    }
}
