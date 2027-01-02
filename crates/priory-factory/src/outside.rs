//! The tools a person's own session calls on the daemon's socket, as `{"outside": {"tool": ...}}`,
//! every other kind of line on that socket, and which of them only a person sends. The guard,
//! `priory`'s own check and the daemon read these tables.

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
    /// The MCP server sends it for `tasks/get` on an ask asked as a task; it never lists it.
    TaskGet,
    /// The MCP server sends it for `tasks/cancel`; it never lists it.
    TaskCancel,
}

impl OutsideTool {
    pub const ALL: [OutsideTool; 11] = [
        OutsideTool::Desk,
        OutsideTool::Asks,
        OutsideTool::Task,
        OutsideTool::Ask,
        OutsideTool::Add,
        OutsideTool::Claim,
        OutsideTool::Answer,
        OutsideTool::Dismiss,
        OutsideTool::SessionEnded,
        OutsideTool::TaskGet,
        OutsideTool::TaskCancel,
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
            OutsideTool::TaskGet => "task_get",
            OutsideTool::TaskCancel => "task_cancel",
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
            | OutsideTool::Add
            | OutsideTool::TaskGet
            | OutsideTool::TaskCancel => None,
            OutsideTool::Claim => Some(&["claim"]),
            OutsideTool::Answer => Some(&["answer"]),
            OutsideTool::Dismiss => Some(&["dismiss"]),
            OutsideTool::SessionEnded => Some(&["hook", "SessionEnd"]),
        }
    }
}

/// Who sends a kind of line on the daemon's socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    /// A run's hook, tool or command.
    Run,
    /// Only a person, from the CLI, the web view or the desk. The daemon refuses it from a run.
    Person,
    /// A run or a person.
    Either,
}

/// One kind of line on the daemon's socket, as the daemon reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketLine {
    Version,
    Guard,
    Private,
    Evidence,
    ConnectorUsed,
    /// A jailed run's proxy, which refused a host.
    SandboxRefused,
    Usage,
    Scoped,
    News,
    /// A run's tool hook, which asks for the says a person sent during the turn.
    Says,
    Gauge,
    Budget,
    Signal,
    Call,
    Proof,
    Progress,
    Gate,
    Add,
    Request,
    Outside,
    Answer,
    HeldAnswer,
    WithdrawAnswer,
    Dismiss,
    Act,
    Overturn,
    LaneAct,
    AutopilotOff,
    Seen,
    AbbotOrder,
    /// A person's read of a report, from the web view.
    ReportRead,
    Read,
    Snooze,
    Ack,
    Choice,
    Comment,
    ReportComments,
    PlanComment,
    PlanUncomment,
    Review,
    Push,
    Subscribe,
    Unsubscribe,
    Todo,
    Label,
    BatchEdit,
    Move,
    /// A person's start, stop or quiz answer of a review guide, from the web view.
    Guide,
    /// A person's start or stop of a task's preview, from `priory preview`.
    Preview,
    Handover,
    /// A person's Seen or hand-over that waits for an undo before it applies, and its undo.
    HeldAct,
    WithdrawAct,
    /// A person takes an ask back from its lead.
    TakeBack,
    /// A person's quiet, from the web view.
    Quiet,
    Deliver,
    Keyboard,
    KeyboardReturn,
    Keys,
    AttachIssued,
}

impl SocketLine {
    pub const ALL: [SocketLine; 59] = [
        SocketLine::Version,
        SocketLine::Guard,
        SocketLine::Private,
        SocketLine::Evidence,
        SocketLine::ConnectorUsed,
        SocketLine::SandboxRefused,
        SocketLine::Usage,
        SocketLine::Scoped,
        SocketLine::News,
        SocketLine::Says,
        SocketLine::Gauge,
        SocketLine::Budget,
        SocketLine::Signal,
        SocketLine::Call,
        SocketLine::Proof,
        SocketLine::Progress,
        SocketLine::Gate,
        SocketLine::Add,
        SocketLine::Request,
        SocketLine::Outside,
        SocketLine::Answer,
        SocketLine::HeldAnswer,
        SocketLine::WithdrawAnswer,
        SocketLine::Dismiss,
        SocketLine::Act,
        SocketLine::Overturn,
        SocketLine::LaneAct,
        SocketLine::AutopilotOff,
        SocketLine::Seen,
        SocketLine::AbbotOrder,
        SocketLine::ReportRead,
        SocketLine::Read,
        SocketLine::Snooze,
        SocketLine::Ack,
        SocketLine::Choice,
        SocketLine::Comment,
        SocketLine::ReportComments,
        SocketLine::PlanComment,
        SocketLine::PlanUncomment,
        SocketLine::Review,
        SocketLine::Push,
        SocketLine::Subscribe,
        SocketLine::Unsubscribe,
        SocketLine::Todo,
        SocketLine::Label,
        SocketLine::BatchEdit,
        SocketLine::Move,
        SocketLine::Guide,
        SocketLine::Preview,
        SocketLine::Handover,
        SocketLine::HeldAct,
        SocketLine::WithdrawAct,
        SocketLine::TakeBack,
        SocketLine::Quiet,
        SocketLine::Deliver,
        SocketLine::Keyboard,
        SocketLine::KeyboardReturn,
        SocketLine::Keys,
        SocketLine::AttachIssued,
    ];

    /// The line's name in a refusal: its key on the socket, or the CLI verb that sends it.
    pub fn name(self) -> &'static str {
        match self {
            SocketLine::Version => "version",
            SocketLine::Guard => "guard",
            SocketLine::Private => "private",
            SocketLine::Evidence => "evidence",
            SocketLine::ConnectorUsed => "connector_used",
            SocketLine::SandboxRefused => "sandbox_refused",
            SocketLine::Usage => "usage",
            SocketLine::Scoped => "scoped",
            SocketLine::News => "news",
            SocketLine::Says => "says",
            SocketLine::Gauge => "gauge",
            SocketLine::Budget => "budget",
            SocketLine::Signal => "signal",
            SocketLine::Call => "call",
            SocketLine::Proof => "proof",
            SocketLine::Progress => "progress",
            SocketLine::Gate => "gate",
            SocketLine::Add => "add",
            SocketLine::Request => "request",
            SocketLine::Outside => "outside",
            SocketLine::Answer => "answer",
            SocketLine::HeldAnswer => "held_answer",
            SocketLine::WithdrawAnswer => "withdraw_answer",
            SocketLine::Dismiss => "dismiss",
            SocketLine::Act => "act",
            SocketLine::Overturn => "overturn",
            SocketLine::LaneAct => "lane_act",
            SocketLine::AutopilotOff => "autopilot_off",
            SocketLine::Seen => "seen",
            SocketLine::AbbotOrder => "abbot_order",
            SocketLine::ReportRead => "report_read",
            SocketLine::Read => "read",
            SocketLine::Snooze => "snooze",
            SocketLine::Ack => "ack",
            SocketLine::Choice => "choice",
            SocketLine::Comment => "comment",
            SocketLine::ReportComments => "report_comments",
            SocketLine::PlanComment => "plan_comment",
            SocketLine::PlanUncomment => "plan_uncomment",
            SocketLine::Review => "review",
            SocketLine::Push => "push",
            SocketLine::Subscribe => "subscribe",
            SocketLine::Unsubscribe => "unsubscribe",
            SocketLine::Todo => "todo",
            SocketLine::Label => "label",
            SocketLine::BatchEdit => "batch_edit",
            SocketLine::Move => "move",
            SocketLine::Guide => "guide",
            SocketLine::Preview => "preview",
            SocketLine::Handover => "handover",
            SocketLine::HeldAct => "held_act",
            SocketLine::WithdrawAct => "withdraw_act",
            SocketLine::TakeBack => "take_back",
            SocketLine::Quiet => "quiet",
            SocketLine::Deliver => "deliver",
            SocketLine::Keyboard => "keyboard",
            SocketLine::KeyboardReturn => "keyboard_return",
            SocketLine::Keys => "keys",
            SocketLine::AttachIssued => "attach_issued",
        }
    }

    /// Who sends it. A run's own `comment` and `reply` on its task's report pass, though `Comment` is
    /// a person's; the daemon checks that the run that sent it is the one the comment names.
    pub fn sender(self) -> Sender {
        match self {
            // Hooks and tools of a run, and the commands a run's agent runs.
            SocketLine::Guard
            | SocketLine::Private
            | SocketLine::Evidence
            | SocketLine::ConnectorUsed
            | SocketLine::SandboxRefused
            | SocketLine::Usage
            | SocketLine::Scoped
            | SocketLine::News
            | SocketLine::Says
            | SocketLine::Gauge
            | SocketLine::Budget
            | SocketLine::Signal
            | SocketLine::Call
            | SocketLine::Proof
            | SocketLine::Request => Sender::Run,
            // `Gate` waits for memory and changes nothing of a person's; `Outside` is checked per
            // tool by `OutsideTool::person`.
            SocketLine::Version
            | SocketLine::Progress
            | SocketLine::Gate
            | SocketLine::Add
            | SocketLine::Outside => Sender::Either,
            SocketLine::Answer
            | SocketLine::HeldAnswer
            | SocketLine::WithdrawAnswer
            | SocketLine::Dismiss
            | SocketLine::Act
            | SocketLine::Overturn
            | SocketLine::LaneAct
            | SocketLine::AutopilotOff
            | SocketLine::Seen
            | SocketLine::AbbotOrder
            | SocketLine::ReportRead
            | SocketLine::Read
            | SocketLine::Snooze
            | SocketLine::Ack
            | SocketLine::Choice
            | SocketLine::Comment
            | SocketLine::ReportComments
            | SocketLine::PlanComment
            | SocketLine::PlanUncomment
            | SocketLine::Review
            | SocketLine::Push
            | SocketLine::Subscribe
            | SocketLine::Unsubscribe
            | SocketLine::Todo
            | SocketLine::Label
            | SocketLine::BatchEdit
            | SocketLine::Move
            | SocketLine::Guide
            | SocketLine::Preview
            | SocketLine::Handover
            | SocketLine::HeldAct
            | SocketLine::WithdrawAct
            | SocketLine::TakeBack
            | SocketLine::Quiet
            | SocketLine::Deliver
            | SocketLine::Keyboard
            | SocketLine::KeyboardReturn
            | SocketLine::Keys
            | SocketLine::AttachIssued => Sender::Person,
        }
    }

    /// The `priory` words that send a person's line, which the guard refuses in a run too. The web
    /// view sends the lines with none, and `attach` sends `AttachIssued` unless `--read-only`, which
    /// the guard checks itself.
    pub fn words(self) -> &'static [&'static [&'static str]] {
        match self {
            SocketLine::Answer => &[&["answer"]],
            SocketLine::Dismiss => &[&["dismiss"]],
            SocketLine::Act => &[
                &["resume"],
                &["cancel"],
                &["revive"],
                &["fresh"],
                &["release"],
                &["say"],
                &["unsay"],
                &["hold"],
            ],
            SocketLine::Overturn => &[&["overturn"]],
            SocketLine::LaneAct | SocketLine::Move => &[&["move"]],
            SocketLine::AutopilotOff => &[&["autopilot"]],
            SocketLine::Seen => &[&["seen"]],
            SocketLine::Snooze => &[&["snooze"]],
            SocketLine::Ack => &[&["ack"]],
            SocketLine::Choice => &[&["report", "pick"]],
            SocketLine::Comment => &[&["report", "resolve"], &["report", "reopen"]],
            SocketLine::Subscribe => &[&["subscribe"]],
            SocketLine::Unsubscribe => &[&["unsubscribe"]],
            SocketLine::Todo => &[&["todo", "add"], &["todo", "done"]],
            SocketLine::Label => &[&["label"]],
            SocketLine::BatchEdit => &[&["batch", "edit"]],
            SocketLine::Handover => &[&["handover"]],
            SocketLine::Preview => &[&["preview"]],
            SocketLine::Deliver => &[&["deliver"]],
            _ => &[],
        }
    }
}

/// Whether the positional words of a `priory` call, after `priory`, start with the words of a person
/// tool or of a line only a person sends.
pub fn person_words(positional: &[&str]) -> bool {
    let tools = OutsideTool::ALL.into_iter().filter_map(OutsideTool::person);
    let lines = SocketLine::ALL
        .into_iter()
        .flat_map(|line| line.words().iter().copied());
    tools
        .chain(lines)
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
    fn each_socket_line_has_its_own_name_and_only_a_persons_line_has_words() {
        let names: std::collections::HashSet<_> =
            SocketLine::ALL.into_iter().map(SocketLine::name).collect();
        assert_eq!(names.len(), SocketLine::ALL.len());
        for line in SocketLine::ALL {
            if line.sender() != Sender::Person {
                assert!(line.words().is_empty(), "{line:?}");
            }
        }
    }

    #[test]
    fn the_guard_takes_the_words_of_every_persons_line_as_a_person_verb() {
        for line in SocketLine::ALL {
            for words in line.words() {
                let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
                assert!(person_verb(&words), "{line:?}: {words:?}");
            }
        }
        for words in [&["attach", "3"][..], &["report", "reply", "1", "ok"]] {
            let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
            let expected = words[0] == "attach";
            assert_eq!(person_verb(&words), expected, "{words:?}");
        }
        let read_only = ["attach", "3", "--read-only"].map(str::to_owned);
        assert!(!person_verb(&read_only));
        let todo_list = ["todo", "list"].map(str::to_owned);
        assert!(!person_verb(&todo_list));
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
