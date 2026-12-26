//! What Claude Code's input row shows, read from its pane.

use super::{
    captured, captured_soon, left_unread, read_answered, read_hung, timed_out, typable, unanswered,
};

/// Whether Claude Code's input row on `pane` still holds the paste of `text`: its
/// `[Pasted text #N +K lines]` placeholder or the start of its first line. None when the pane shows
/// no input row, as a harness other than Claude Code. An error when tmux could not capture the pane.
pub fn holds_paste(pane: &str, text: &str) -> Result<Option<bool>, String> {
    Ok(input_holds(&captured(pane, false)?, text))
}

/// Whether Claude Code's input row on `pane` is empty or shows only its hint, such as
/// `Try "how does <filepath> work?"`. A person's half-typed words are not empty. None when the pane
/// shows no input row. An error when tmux could not capture the pane.
pub fn input_empty(pane: &str) -> Result<Option<bool>, String> {
    Ok(empty(&captured(pane, false)?))
}

fn empty(screen: &[String]) -> Option<bool> {
    let row = screen[input_row(screen)?].strip_prefix('❯')?.trim();
    Some(row.is_empty() || (row.starts_with("Try \"") && row.ends_with('"')))
}

/// A dialog that shows where Claude Code's input row should be.
#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    /// What it asks: the lines above its first option, joined, or empty when none shows.
    pub question: String,
    /// Its lines from the question down, which change when a person moves its selection.
    pub shown: String,
    /// The keys that answer Claude Code's offer to resume a long session from a summary, when this
    /// is that offer.
    pub resume: Option<ResumeKeys>,
}

/// The key of each answer to Claude Code's offer to resume a long session from a summary.
#[derive(Debug, Clone, PartialEq)]
pub struct ResumeKeys {
    /// The key of `Resume from summary`.
    pub summary: String,
    /// The key of `Resume full session as-is`.
    pub full: String,
}

/// The dialog `pane` shows where Claude Code's input row should be, as its offer to install
/// an LSP plugin: one of the last three lines, with no input row below it, starts its footer with
/// `enter to confirm`. A live read of that offer in Claude Code 2.1.357 showed that footer, in lower
/// case; 2.1.358 holds no such string whole, as it builds the footer from parts. A narrow pane
/// wraps the footer, so the match reads on across the next lines. A paste and its Enter there
/// answer the dialog. An error when tmux could not capture the pane within the loop timeout, or
/// when a capture of it got no answer a short while ago.
pub fn shows_dialog(pane: &str) -> Result<Option<Dialog>, String> {
    if unanswered() {
        return Err("an earlier tmux call gave no answer".to_owned());
    }
    if let Some(error) = left_unread(pane) {
        return Err(error);
    }
    match captured_soon(pane) {
        Ok(screen) => {
            read_answered(pane);
            Ok(dialog(&screen))
        }
        Err(error) => {
            if timed_out(&error) {
                read_hung(pane, &error);
            }
            Err(error)
        }
    }
}

fn dialog(screen: &[String]) -> Option<Dialog> {
    // A person's draft fills the lines down to the input row's closing rule, so the read starts below it.
    let below = input_row(screen).map_or(0, |at| {
        screen[at + 1..]
            .iter()
            .position(|line| rule(line))
            .map_or(at + 1, |closing| at + 2 + closing)
    });
    let tail = screen.len().saturating_sub(3).max(below);
    let footer = (tail..screen.len()).find(|&from| {
        let read: String = screen[from..]
            .iter()
            .flat_map(|line| line.chars())
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        read.starts_with("entertoconfirm")
    })?;
    // Only the lines right above the footer hold its options, never the agent's text further up.
    let lines: Vec<&str> = screen[below.max(footer.saturating_sub(OPTION_LINES))..footer]
        .iter()
        .map(|line| unboxed(line))
        .collect();
    // The options right above the footer, so a list the agent wrote above the dialog is none.
    let block = lines.len()
        - lines
            .iter()
            .rev()
            .take_while(|line| option(line).is_some())
            .count();
    let first = (block < lines.len())
        .then_some(block)
        .or_else(|| lines.iter().position(|line| option(line).is_some()));
    let start = first.map_or(0, |first| question_start(&lines, first));
    let question = lines[start..first.unwrap_or(start)]
        .iter()
        .filter(|line| !line.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let shown = lines[start..].join("\n");
    let keys = |label: &str| -> Vec<String> {
        lines[block..]
            .iter()
            .filter_map(|line| option(line))
            .filter(|(_, text)| text.starts_with(label))
            .filter_map(|(key, _)| key)
            .collect()
    };
    let resume = match (
        keys("Resume from summary").as_slice(),
        keys("Resume full session as-is").as_slice(),
    ) {
        ([summary], [full]) if summary != full => Some(ResumeKeys {
            summary: summary.clone(),
            full: full.clone(),
        }),
        _ => None,
    };
    Some(Dialog {
        question,
        shown,
        resume,
    })
}

/// How many lines above its first option a dialog's question may take.
const QUESTION_LINES: usize = 3;

/// How many lines above its footer a dialog's question and options may take.
const OPTION_LINES: usize = 10;

/// Where the question above the option at `first` starts: the block of at most
/// [`QUESTION_LINES`] lines right above it, which a blank line, a rule, an option or the agent's
/// text ends.
fn question_start(lines: &[&str], first: usize) -> usize {
    let mut start = first;
    while start > 0 && lines[start - 1].is_empty() {
        start -= 1;
    }
    let mut taken = 0;
    while start > 0
        && taken < QUESTION_LINES
        && !lines[start - 1].is_empty()
        && !rule(lines[start - 1])
        && !lines[start - 1].starts_with(['●', '⎿', '✻'])
        && option(lines[start - 1]).is_none()
    {
        start -= 1;
        taken += 1;
    }
    start
}

/// A dialog's line without the box Claude Code may draw around it, trimmed.
fn unboxed(line: &str) -> &str {
    line.trim()
        .trim_matches(|c| matches!(c, '│' | '╭' | '╮' | '╰' | '╯'))
        .trim()
}

/// An option of a dialog: `❯ 1. Label`, `2. Label` or `❯ Label`, with its digit when it shows one.
fn option(line: &str) -> Option<(Option<String>, &str)> {
    let marked = line.strip_prefix('❯').map(str::trim_start);
    let rest = marked.unwrap_or(line);
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    match rest[digits..].strip_prefix(". ") {
        Some(text) if digits > 0 => Some((Some(rest[..digits].to_owned()), text.trim())),
        _ => marked.map(|text| (None, text)),
    }
}

/// Where Claude Code draws its input row: `❯ ` right below a rule of `─`, the last such pair.
fn input_row(screen: &[String]) -> Option<usize> {
    (1..screen.len())
        .rev()
        .find(|&at| rule(&screen[at - 1]) && screen[at].starts_with('❯'))
}

fn rule(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && line.chars().all(|c| c == '─')
}

fn input_holds(screen: &[String], text: &str) -> Option<bool> {
    let row = screen[input_row(screen)?].strip_prefix('❯')?.trim();
    let typed = typable(text);
    let head: String = typed
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .take(20)
        .collect();
    Some(row.starts_with("[Pasted text #") || (!head.is_empty() && row.starts_with(&head)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn screen(input: &str) -> Vec<String> {
        [
            "  Next: review and merge the pull request.",
            "✻ Brewed for 17s",
            &"─".repeat(40),
            input,
            &"─".repeat(40),
            "  ⏵⏵ auto mode on (shift+tab to cycle)",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    const SAY: &str = "A person says: rebase on main.\nEnd this step by calling the result tool.";

    #[test]
    fn a_collapsed_or_a_short_paste_in_the_input_row_is_held() {
        assert_eq!(
            input_holds(&screen("❯ [Pasted text #2 +4 lines]"), SAY),
            Some(true)
        );
        assert_eq!(
            input_holds(&screen("❯ A person says: rebase on main."), SAY),
            Some(true)
        );
    }

    #[test]
    fn an_empty_input_row_or_its_hint_holds_no_paste() {
        assert_eq!(input_holds(&screen("❯"), SAY), Some(false));
        assert_eq!(
            input_holds(&screen("❯ Try \"how does <filepath> work?\""), SAY),
            Some(false)
        );
    }

    #[test]
    fn a_submitted_prompt_in_the_transcript_is_not_the_input_row() {
        let mut shown = screen("❯");
        shown.insert(0, "❯ A person says: rebase on main.".to_owned());
        assert_eq!(input_holds(&shown, SAY), Some(false));
    }

    #[test]
    fn a_pane_without_an_input_row_cannot_tell() {
        let shown = ["$ fake turn 1 ended".to_owned()];
        assert_eq!(input_holds(&shown, SAY), None);
        assert_eq!(input_holds(&[], SAY), None);
    }

    #[test]
    fn only_an_empty_row_or_its_hint_reads_empty() {
        assert_eq!(empty(&screen("❯")), Some(true));
        assert_eq!(
            empty(&screen("❯ Try \"how does main.rs work?\"")),
            Some(true)
        );
        assert_eq!(empty(&screen("❯ wait, I am typ")), Some(false));
        assert_eq!(
            empty(&screen("❯ wait[Pasted text #1 +4 lines]")),
            Some(false)
        );
        assert_eq!(empty(&["$ fake turn 1 ended".to_owned()]), None);
    }

    fn lines(screen: &str) -> Vec<String> {
        screen.lines().map(str::to_owned).collect()
    }

    fn shows(screen: &[String]) -> bool {
        dialog(screen).is_some()
    }

    /// Claude Code 2.1.358's offer to resume a long session from a summary, as a resumed run showed it.
    const RESUME: &str = "Claude Code v2.1.358\n\n This session is 1h 15m old and 335.2k tokens.\n Resuming the full session uses a lot of your usage limits. Resuming from a summary uses less.\n\n ❯ 1. Resume from summary (instant, recommended)\n   2. Resume full session as-is\n   3. Don't ask again\n\n enter to confirm · esc to cancel";

    #[test]
    fn the_offer_to_resume_from_a_summary_gives_its_question_and_keys() {
        let shown = dialog(&lines(RESUME)).unwrap();
        assert_eq!(
            shown.question,
            "This session is 1h 15m old and 335.2k tokens. Resuming the full session uses a lot of your usage limits. Resuming from a summary uses less."
        );
        let keys = shown.resume.unwrap();
        assert_eq!((keys.summary.as_str(), keys.full.as_str()), ("1", "2"));
        let moved = dialog(&lines(
            &RESUME
                .replace("❯ 1.", "  1.")
                .replace("  2. Resume", "❯ 2. Resume"),
        ))
        .unwrap();
        assert_ne!(
            moved.shown, shown.shown,
            "a moved selection changes what shows"
        );
        assert_eq!(moved.question, shown.question);
    }

    #[test]
    fn any_other_dialog_has_its_question_and_no_keys() {
        let offer = dialog(&lines(
            "Claude Code v2.1.357\n\n Install this LSP plugin?\n ❯ 1. Not now\n   2. Install\n enter to confirm · esc to cancel",
        ))
        .unwrap();
        assert_eq!(offer.question, "Install this LSP plugin?");
        assert_eq!(offer.resume, None);
        let below_a_reply = dialog(&lines(
            "● Done.\n Install this LSP plugin?\n ❯ 1. Not now\n enter to confirm · esc to cancel",
        ))
        .unwrap();
        assert_eq!(below_a_reply.question, "Install this LSP plugin?");
        let quoted = dialog(&lines(
            "● It offers:\n  1. Resume from summary\n  2. Resume full session as-is\n Install this LSP plugin?\n ❯ 1. Not now\n   2. Install\n enter to confirm · esc to cancel",
        ))
        .unwrap();
        assert_eq!(quoted.resume, None, "the agent's list is no offer");
        assert_eq!(quoted.question, "Install this LSP plugin?");
        let unlisted = dialog(&lines(
            "● Done.\n Pick a file\n enter to confirm · esc to cancel",
        ))
        .unwrap();
        assert_eq!(unlisted.question, "");
        assert!(
            unlisted.shown.contains("Pick a file"),
            "its lines still tell a change"
        );
        let one = dialog(&lines(
            &RESUME.replace("   2. Resume full session as-is\n", ""),
        ))
        .unwrap();
        assert_eq!(one.resume, None, "only both answers make the offer");
        let boxed = dialog(&lines(
            "╭──────────╮\n│ Accessing workspace: │\n│ ❯ No, exit │\n│   Yes, I trust this folder │\n╰──────────╯\n Enter to confirm · Esc to cancel",
        ))
        .unwrap();
        assert_eq!(boxed.question, "Accessing workspace:");
    }

    #[test]
    fn a_startup_dialog_in_place_of_the_input_row_is_a_dialog() {
        // Claude Code 2.1.357's LSP plugin offer, as a resumed run showed it.
        let offer = lines(
            "Claude Code v2.1.357\n Install this LSP plugin?\n ❯ 1. Not now\n   2. Install\n enter to confirm · esc to cancel",
        );
        assert!(shows(&offer));
        let trust = lines(
            "────────────────\n Accessing workspace:\n ❯ No, exit\n   Yes, I trust this folder\n Enter to confirm · Esc to cancel",
        );
        assert!(shows(&trust));
        let wrapped = lines(
            "Install this LSP plugin?\n❯ 1. Not now\n  2. Install\nenter to\nconfirm · esc to cancel",
        );
        assert!(shows(&wrapped), "a narrow pane wraps the footer");
    }

    #[test]
    fn an_input_row_below_an_old_hint_is_no_dialog() {
        assert!(!shows(&screen("❯")));
        let mut shown = screen("❯");
        shown.insert(0, "  Press enter to confirm the plan".to_owned());
        assert!(!shows(&shown));
        assert!(!shows(&["$ fake turn 1 ended".to_owned()]));
        let quoted = lines("The page says: press Enter to confirm.\n› Ask Codex");
        assert!(!shows(&quoted));
    }

    #[test]
    fn a_persons_draft_above_the_closing_rule_is_no_dialog() {
        let mut draft = screen("❯ first line of a draft");
        draft.insert(4, "  Enter to confirm the plan, I wrote".to_owned());
        assert!(!shows(&draft), "{draft:?}");
        let mut unclosed = screen("❯ first line of a draft");
        unclosed.truncate(4);
        unclosed.push("enter to confirm · esc to cancel".to_owned());
        assert!(
            shows(&unclosed),
            "with no closing rule the read starts below the row"
        );
        let mut below = screen("❯");
        below.push("Install this LSP plugin?".to_owned());
        below.push("enter to confirm · esc to cancel".to_owned());
        assert!(shows(&below), "a dialog below an old input row still shows");
    }

    proptest! {
        #[test]
        fn any_screen_and_text_returns_without_panicking(
            lines in proptest::collection::vec(".{0,60}", 0..8),
            text in ".{0,80}",
        ) {
            let _ = input_holds(&lines, &text);
            let _ = dialog(&lines);
            let _ = empty(&lines);
        }
    }
}
