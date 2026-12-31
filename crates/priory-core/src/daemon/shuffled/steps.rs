//! The steps a sequence is made of. Each field is a small number that picks among what exists at
//! that point, such as the task, the pull request or the ask, modulo how many there are, so any
//! sequence applies and a shrunk one still reads as the same story.

use proptest::prelude::*;

/// One thing that happens to the factory. Its `Debug` form is the Rust that builds it, so a failing
/// sequence pastes into a test as `vec![Step::..., ...]`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Step {
    /// An issue labeled for an agent, 0 or 1, which requests a task once.
    Request {
        issue: u8,
    },
    /// The live run of task `task` pushes `stack` branches, bottom first, and sends its result.
    Result {
        task: u8,
        failed: bool,
        stack: u8,
    },
    /// The live run of task `task` asks a person, and its turn ends.
    Ask {
        task: u8,
    },
    /// The live run of task `task` asks a person and works on: its turn goes on.
    AskOn {
        task: u8,
    },
    /// An API error ends the turn of task `task`'s live run: one that passes, a usage limit or a
    /// login that ended, by `error`.
    ApiError {
        task: u8,
        error: u8,
    },
    /// The daemon cannot read the branch of pull request `pull` of task `task` in its worktree at
    /// the task's next result.
    Unread {
        task: u8,
        pull: u8,
    },
    /// The agent of task `task` commits on the branch of pull request `pull` in its worktree and
    /// does not push it, or its push fails.
    Unpushed {
        task: u8,
        pull: u8,
    },
    /// A person pushes a new head to pull request `pull` of task `task`. No event says so.
    Push {
        task: u8,
        pull: u8,
    },
    /// Check `check` concludes at the head of a pull request of task `task`.
    Green {
        task: u8,
        pull: u8,
        check: u8,
    },
    Red {
        task: u8,
        pull: u8,
        check: u8,
    },
    /// Every check at the head of the pull request passes, in one poll.
    AllGreen {
        task: u8,
        pull: u8,
    },
    Cancelled {
        task: u8,
        pull: u8,
        check: u8,
    },
    /// Check `check` concludes at an older head of the pull request, reported late.
    Late {
        task: u8,
        pull: u8,
        check: u8,
        red: bool,
    },
    /// The intake delivers the `back`-th newest event again, with its id.
    Again {
        back: u8,
    },
    /// The daemon crashed before it acknowledged its last read, so the log hands its newest
    /// `count % 4 + 1` messages again, in order.
    Reread {
        count: u8,
    },
    Comment {
        task: u8,
        pull: u8,
    },
    Merge {
        task: u8,
        pull: u8,
    },
    Close {
        task: u8,
        pull: u8,
    },
    /// The clock moves on, then a pass runs.
    Elapse {
        seconds: u32,
    },
    /// The oldest head read the daemon started ends: GitHub answers with the head, or fails.
    HeadRead {
        fails: bool,
    },
    /// The oldest head read the daemon started ends a moment before GitHub moved the head: it names
    /// the head before the pull request's newest one.
    LateRead,
    /// A person answers open ask `ask` with its option `option`, at its revision or one before.
    Answer {
        ask: u8,
        option: u8,
        stale: bool,
    },
    /// A person answers with a hold of `seconds` for undo.
    HeldAnswer {
        ask: u8,
        option: u8,
        seconds: u8,
    },
    /// The person undoes the newest held answer.
    Undo,
    Dismiss {
        ask: u8,
    },
    Say {
        task: u8,
    },
    Hold {
        task: u8,
    },
    Release {
        task: u8,
    },
    /// A task of the planned workflow is requested. With `approval` 1 to 3 its request names an
    /// outside ask that attached the plan: answered by a person with the option marked as approving
    /// it, by autopilot with that option, or by a person with an unmarked option.
    Planned {
        approval: u8,
    },
    /// The newest planned task's plan run writes `.priory/plan.md` and sends its result. With
    /// `say`, a person's words then join the next step's queued prompt, and with `edit`, the plan
    /// is edited again, both before the daemon's next pass.
    PlanResult {
        edit: bool,
        say: bool,
    },
    /// Someone edits the newest planned task's `.priory/plan.md`.
    PlanEdit,
    /// A person revives task `task` at `implement` once it failed or was dropped, though a newer
    /// task of its key may have ended.
    Reopen {
        task: u8,
    },
    /// An issue, 0 or 1, is requested in band `now`, ahead of the others in `today`.
    Urgent {
        issue: u8,
    },
    /// The live run of task `task` ends its memory grants, then asks for one of 2 or 6 GB, or with
    /// 0 for none.
    Build {
        task: u8,
        gb: u8,
    },
    /// The machine's free memory becomes one of `grants::FREE`, by `free`.
    Room {
        free: u8,
    },
    /// The daemon stops and starts on the same state.
    Restart,
    /// The daemon is replaced while a run's hook waits, which then sends its last line again.
    Upgrade,
    /// With `[moves]`, this runner's machine fills up, so its queued tasks wait for room, or has
    /// room again.
    Full {
        on: bool,
    },
    /// Runner `b` says it is alive and reads offers, and sends a want.
    Want,
    /// Runner `b` answers the newest offer it has not answered: `how` 0 claims, 1 declines and 2
    /// claims with a claim the log hands twice.
    Reply {
        how: u8,
    },
}

fn task() -> impl Strategy<Value = u8> {
    0..2u8
}

fn pull() -> impl Strategy<Value = u8> {
    0..3u8
}

fn check() -> impl Strategy<Value = u8> {
    0..2u8
}

/// An ask's option, mostly its first, which moves a task on: `open`, `try again`.
fn option() -> impl Strategy<Value = u8> {
    prop_oneof![6 => Just(0u8), 1 => Just(1u8)]
}

/// One step, weighted towards what moves a task: results, checks and answers.
pub(super) fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0..2u8).prop_map(|issue| Step::Request { issue }),
        6 => (task(), prop::bool::weighted(0.08), 1..=3u8)
            .prop_map(|(task, failed, stack)| Step::Result { task, failed, stack }),
        2 => task().prop_map(|task| Step::Ask { task }),
        1 => (task(), pull()).prop_map(|(task, pull)| Step::Unread { task, pull }),
        1 => (task(), pull()).prop_map(|(task, pull)| Step::Unpushed { task, pull }),
        2 => task().prop_map(|task| Step::AskOn { task }),
        1 => (task(), 0..3u8).prop_map(|(task, error)| Step::ApiError { task, error }),
        2 => (task(), pull()).prop_map(|(task, pull)| Step::Push { task, pull }),
        10 => (task(), pull(), check()).prop_map(|(task, pull, check)| Step::Green { task, pull, check }),
        5 => (task(), pull()).prop_map(|(task, pull)| Step::AllGreen { task, pull }),
        3 => (task(), pull(), check()).prop_map(|(task, pull, check)| Step::Red { task, pull, check }),
        2 => (task(), pull(), check())
            .prop_map(|(task, pull, check)| Step::Cancelled { task, pull, check }),
        2 => (task(), pull(), check(), any::<bool>())
            .prop_map(|(task, pull, check, red)| Step::Late { task, pull, check, red }),
        2 => (0..4u8).prop_map(|back| Step::Again { back }),
        2 => (0..4u8).prop_map(|count| Step::Reread { count }),
        1 => (task(), pull()).prop_map(|(task, pull)| Step::Comment { task, pull }),
        2 => (task(), pull()).prop_map(|(task, pull)| Step::Merge { task, pull }),
        1 => (task(), pull()).prop_map(|(task, pull)| Step::Close { task, pull }),
        4 => prop::sample::select(vec![2u32, 6, 11, 95, 400, 3_700, 3_700])
            .prop_map(|seconds| Step::Elapse { seconds }),
        2 => any::<bool>().prop_map(|fails| Step::HeadRead { fails }),
        1 => Just(Step::LateRead),
        6 => (0..3u8, option(), prop::bool::weighted(0.15))
            .prop_map(|(ask, option, stale)| Step::Answer { ask, option, stale }),
        3 => (0..3u8, option(), 1..=10u8)
            .prop_map(|(ask, option, seconds)| Step::HeldAnswer { ask, option, seconds }),
        2 => Just(Step::Undo),
        1 => (0..3u8).prop_map(|ask| Step::Dismiss { ask }),
        4 => task().prop_map(|task| Step::Say { task }),
        1 => task().prop_map(|task| Step::Hold { task }),
        1 => task().prop_map(|task| Step::Release { task }),
        1 => (0..4u8).prop_map(|approval| Step::Planned { approval }),
        1 => (any::<bool>(), any::<bool>()).prop_map(|(edit, say)| Step::PlanResult { edit, say }),
        1 => Just(Step::PlanEdit),
        1 => task().prop_map(|task| Step::Reopen { task }),
        1 => (0..2u8).prop_map(|issue| Step::Urgent { issue }),
        2 => (task(), prop::sample::select(vec![0u8, 2, 6]))
            .prop_map(|(task, gb)| Step::Build { task, gb }),
        2 => (0..4u8).prop_map(|free| Step::Room { free }),
        1 => Just(Step::Restart),
        1 => Just(Step::Upgrade),
    ]
}

/// One step, or now and then a say, a result and green checks in a row on one task, which a
/// search of single steps seldom chains.
pub(super) fn chunk() -> impl Strategy<Value = Vec<Step>> {
    prop_oneof![
        12 => step().prop_map(|step| vec![step]),
        1 => (task(), 1..=3u8, pull()).prop_map(|(task, stack, pull)| vec![
            Step::Say { task },
            Step::Result { task, failed: false, stack },
            Step::AllGreen { task, pull },
        ]),
        1 => held_asleep(),
        1 => planned(),
        1 => older_back(),
    ]
}

/// A planned task's request, its plan's result, and now and then an edit or a person's answer.
fn planned() -> impl Strategy<Value = Vec<Step>> {
    (
        0..4u8,
        prop::bool::weighted(0.3),
        prop::bool::weighted(0.3),
        prop::bool::weighted(0.2),
        0..3u8,
    )
        .prop_map(|(approval, edit, say, later, ask)| {
            let mut steps = vec![Step::Planned { approval }, Step::PlanResult { edit, say }];
            if later {
                steps.push(Step::PlanEdit);
            }
            steps.push(Step::Answer {
                ask,
                option: 0,
                stale: false,
            });
            steps
        })
}

/// The oldest task fails, a new request of its issue makes a newer task of its key that ends, and
/// a person revives the older one.
fn older_back() -> impl Strategy<Value = Vec<Step>> {
    any::<bool>().prop_map(|passes| {
        vec![
            Step::Result {
                task: 0,
                failed: true,
                stack: 1,
            },
            Step::Request { issue: 0 },
            Step::Result {
                task: 1,
                failed: !passes,
                stack: 1,
            },
            Step::Answer {
                ask: 0,
                option: 1,
                stale: false,
            },
            Step::Reopen { task: 0 },
        ]
    })
}

/// A hold on a running task, a turn that ends asleep on an ask or on gates, news or a person's
/// words while it is held, sometimes a restart, then the release.
fn held_asleep() -> impl Strategy<Value = Vec<Step>> {
    task().prop_flat_map(|task| {
        let news = (pull(), check(), 0..3u8).prop_flat_map(move |(pull, check, ask)| {
            prop::sample::select(vec![
                Step::Say { task },
                Step::Answer {
                    ask,
                    option: 0,
                    stale: false,
                },
                Step::Comment { task, pull },
                Step::Red { task, pull, check },
            ])
        });
        (
            any::<bool>(),
            prop::collection::vec(news, 0..=2),
            any::<bool>(),
        )
            .prop_map(move |(asks, news, restart)| {
                let sleeps = match asks {
                    true => Step::Ask { task },
                    false => Step::Result {
                        task,
                        failed: false,
                        stack: 1,
                    },
                };
                let mut steps = vec![Step::Hold { task }, sleeps];
                steps.extend(news);
                if restart {
                    steps.push(Step::Restart);
                }
                steps.push(Step::Release { task });
                steps
            })
    })
}

/// One step of a shuffle with moves: any step, or one that fills the machine, sends `b`'s want, or
/// answers an offer. A fill, a want and the clock's 11 minutes make an offer; the log's hour moves
/// a late answer past its want's life.
pub(super) fn moves_chunk() -> impl Strategy<Value = Vec<Step>> {
    prop_oneof![
        6 => chunk(),
        2 => any::<bool>().prop_map(|on| vec![Step::Full { on }]),
        2 => Just(vec![Step::Want]),
        3 => (0..3u8).prop_map(|how| vec![Step::Reply { how }]),
        2 => (0..3u8).prop_map(|how| vec![
            Step::Full { on: true },
            Step::Elapse { seconds: 660 },
            Step::Want,
            Step::Elapse { seconds: 2 },
            Step::Reply { how },
        ]),
    ]
}

/// A sequence a person can paste into a test.
pub(super) fn pasteable(steps: &[Step]) -> String {
    let lines: String = steps
        .iter()
        .map(|step| format!("        Step::{step:?},\n"))
        .collect();
    format!("    let steps = vec![\n{lines}    ];")
}
