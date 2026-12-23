//! What Claude Code's input row shows, read from its pane.

use super::{captured, typable};

/// Whether Claude Code's input row on `pane` still holds the paste of `text`: its
/// `[Pasted text #N +K lines]` placeholder or the start of its first line. None when the pane shows
/// no input row, as a harness other than Claude Code. An error when tmux could not capture the pane.
pub fn holds_paste(pane: &str, text: &str) -> Result<Option<bool>, String> {
    Ok(input_holds(&captured(pane, false)?, text))
}

/// Claude Code draws its input row as `❯ ` right below a rule of `─`.
fn input_holds(screen: &[String], text: &str) -> Option<bool> {
    let row = screen.windows(2).rev().find_map(|pair| {
        let rule = pair[0].trim();
        let ruled = !rule.is_empty() && rule.chars().all(|c| c == '─');
        pair[1].strip_prefix('❯').filter(|_| ruled)
    })?;
    let row = row.trim();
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

    proptest! {
        #[test]
        fn any_screen_and_text_returns_without_panicking(
            lines in proptest::collection::vec(".{0,60}", 0..8),
            text in ".{0,80}",
        ) {
            let _ = input_holds(&lines, &text);
        }
    }
}
