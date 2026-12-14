//! The tools a person's own session calls on the daemon's socket, as `{"outside": {"tool": ...}}`,
//! and which of them only a person calls. The guard, `priory`'s own check and the daemon read this
//! one table.

/// One tool of a session Priory did not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutsideTool {
    Desk,
    Asks,
    Task,
    Ask,
    Add,
    Claim,
    Answer,
    Dismiss,
    /// The plugin's `SessionEnd` hook sends it; the MCP server never serves it.
    SessionEnded,
}

impl OutsideTool {
    pub const ALL: [OutsideTool; 9] = [
        OutsideTool::Desk,
        OutsideTool::Asks,
        OutsideTool::Task,
        OutsideTool::Ask,
        OutsideTool::Add,
        OutsideTool::Claim,
        OutsideTool::Answer,
        OutsideTool::Dismiss,
        OutsideTool::SessionEnded,
    ];

    /// The tool's name on the socket.
    pub fn name(self) -> &'static str {
        match self {
            OutsideTool::Desk => "desk",
            OutsideTool::Asks => "asks",
            OutsideTool::Task => "task",
            OutsideTool::Ask => "ask",
            OutsideTool::Add => "add",
            OutsideTool::Claim => "claim",
            OutsideTool::Answer => "answer",
            OutsideTool::Dismiss => "dismiss",
            OutsideTool::SessionEnded => "session_ended",
        }
    }

    /// The tool named `name`, if any.
    pub fn parse(name: &str) -> Option<OutsideTool> {
        OutsideTool::ALL
            .into_iter()
            .find(|tool| tool.name() == name)
    }

    /// The `priory` words a person runs for a tool only a person calls, such as `claim`; none for a
    /// tool a run calls too. A claim's release and a session's end change a person's claims.
    pub fn person(self) -> Option<&'static [&'static str]> {
        match self {
            OutsideTool::Desk
            | OutsideTool::Asks
            | OutsideTool::Task
            | OutsideTool::Ask
            | OutsideTool::Add => None,
            OutsideTool::Claim => Some(&["claim"]),
            OutsideTool::Answer => Some(&["answer"]),
            OutsideTool::Dismiss => Some(&["dismiss"]),
            OutsideTool::SessionEnded => Some(&["hook", "SessionEnd"]),
        }
    }
}

/// Whether the positional words of a `priory` call, after `priory`, start with a person tool's.
pub fn person_words(positional: &[&str]) -> bool {
    OutsideTool::ALL
        .into_iter()
        .filter_map(OutsideTool::person)
        .any(|words| positional.starts_with(words))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::person_verb;

    #[test]
    fn each_tool_parses_back_from_its_name() {
        for tool in OutsideTool::ALL {
            assert_eq!(OutsideTool::parse(tool.name()), Some(tool));
        }
        assert_eq!(OutsideTool::parse("release"), None);
    }

    #[test]
    fn the_guard_takes_every_person_tool_as_a_person_verb_and_no_other() {
        for tool in OutsideTool::ALL {
            let words = match tool.person() {
                Some(words) => words.iter().map(|word| word.to_string()).collect(),
                None => vec![tool.name().to_owned()],
            };
            let guarded = person_verb(&words);
            assert_eq!(guarded, tool.person().is_some(), "{tool:?}: {words:?}");
        }
    }
}
