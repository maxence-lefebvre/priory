//! What Claude Code's input row shows, read from its pane.

use super::{captured, typable};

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

/// Whether `pane` shows a dialog where Claude Code's input row should be, as its offer to install
/// an LSP plugin: one of the last three lines, with no input row below it, starts its footer with
/// `enter to confirm`. A live read of that offer in Claude Code 2.1.357 showed that footer, in lower
/// case; 2.1.358 holds no such string whole, as it builds the footer from parts. A narrow pane
/// wraps the footer, so the match reads on across the next lines. A paste and its Enter there
/// answer the dialog. An error when tmux could not capture the pane.
pub fn shows_dialog(pane: &str) -> Result<bool, String> {
    Ok(dialog(&captured(pane, false)?))
}

fn dialog(screen: &[String]) -> bool {
    let below = input_row(screen).map_or(0, |at| at + 1);
    let tail = screen.len().saturating_sub(3).max(below);
    (tail..screen.len()).any(|from| {
        let read: String = screen[from..]
            .iter()
            .flat_map(|line| line.chars())
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        read.starts_with("entertoconfirm")
    })
}

/// Where Claude Code draws its input row: `❯ ` right below a rule of `─`, the last such pair.
fn input_row(screen: &[String]) -> Option<usize> {
    (1..screen.len()).rev().find(|&at| {
        let rule = screen[at - 1].trim();
        !rule.is_empty() && rule.chars().all(|c| c == '─') && screen[at].starts_with('❯')
    })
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

    #[test]
    fn a_startup_dialog_in_place_of_the_input_row_is_a_dialog() {
        // Claude Code 2.1.357's LSP plugin offer, as a resumed run showed it.
        let offer = lines(
            "Claude Code v2.1.357\n Install this LSP plugin?\n ❯ 1. Not now\n   2. Install\n enter to confirm · esc to cancel",
        );
        assert!(dialog(&offer));
        let trust = lines(
            "────────────────\n Accessing workspace:\n ❯ No, exit\n   Yes, I trust this folder\n Enter to confirm · Esc to cancel",
        );
        assert!(dialog(&trust));
        let wrapped = lines(
            "Install this LSP plugin?\n❯ 1. Not now\n  2. Install\nenter to\nconfirm · esc to cancel",
        );
        assert!(dialog(&wrapped), "a narrow pane wraps the footer");
    }

    #[test]
    fn an_input_row_below_an_old_hint_is_no_dialog() {
        assert!(!dialog(&screen("❯")));
        let mut shown = screen("❯");
        shown.insert(0, "  Press enter to confirm the plan".to_owned());
        assert!(!dialog(&shown));
        assert!(!dialog(&["$ fake turn 1 ended".to_owned()]));
        let quoted = lines("The page says: press Enter to confirm.\n› Ask Codex");
        assert!(!dialog(&quoted));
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
