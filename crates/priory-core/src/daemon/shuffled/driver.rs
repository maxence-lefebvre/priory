//! Plays steps through the daemon's own functions on a state file in a temporary folder, with the
//! fake GitHub of `github.rs` behind the seams that read heads, open pull requests and answer
//! head reads. No tmux, no agent process and no sleep: a run is the row `state::start` writes, and
//! its turn ends with the `Stop` hook line the daemon takes.

use super::clock;
use super::github::{GitHub, REPO, State};
use super::steps::Step;
use crate::daemon::*;
use crate::tools::undo::{HeldAnswer, Withdraw, WithdrawLine};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const WORKFLOW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve-pr", failed = "stop" }

[[steps]]
id = "approve-pr"
decides = "human"
effect = "none"
approves = ["open-pr"]
options = ["open", "stop"]
next = { open = "open-pr", stop = "stop" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
next = { opened = "done", failed = "stop" }
"#;

/// A plan step a person approves before the build, which may take an approval from before the
/// task.
const PLANNED: &str = r#"
start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
prompt = "Plan the issue."
effect = "reversible"
next = { passed = "approve-plan", failed = "stop" }

[[steps]]
id = "approve-plan"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
approves_plan = "approved"
next = { approved = "build", rejected = "stop" }

[[steps]]
id = "build"
decides = "model"
agent = "implementer"
prompt = "Build the plan."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

/// The plan a planned task's run writes, and the one an outside ask attaches.
const PLAN: &str = "# Plan\n- add the widget\n";

/// The options of the outside ask that approves a plan before its task: the first approves it.
const APPROVING: [&str; 2] = ["Build it", "Build it with changes"];

const AGENT: &str = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\nYou implement one issue.\n";

const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
"#;

/// What a step did, for the rules to judge.
#[derive(Debug, Default)]
pub(super) struct Done {
    /// The step did nothing, as when it names a task with no live run.
    pub(super) skipped: bool,
    /// A person's answer, its reply and the revision it named.
    pub(super) answered: Option<Answered>,
    /// The step delivered a message the inbox held already.
    pub(super) again: bool,
    /// The task a person's release named.
    pub(super) released: Option<i64>,
}

#[derive(Debug)]
pub(super) struct Answered {
    pub(super) ask: i64,
    pub(super) revision: i64,
    pub(super) current: i64,
    pub(super) text: String,
    pub(super) reply: Result<String, String>,
    pub(super) held: bool,
}

pub(super) struct Pushed {
    pub(super) task: i64,
    pub(super) branches: Vec<String>,
    pub(super) commit: String,
    pub(super) after: usize,
    /// The commit of each branch in the task's worktree when it sent the result.
    pub(super) heads: BTreeMap<String, String>,
}

/// A held answer the person may still undo.
pub(super) struct Held {
    pub(super) ask: i64,
    pub(super) call: uuid::Uuid,
}

pub(super) struct Shuffle {
    dir: PathBuf,
    pub(super) factory: Factory,
    pub(super) db: Connection,
    kit: crate::kit::Fetchers,
    pub(super) github: GitHub,
    pub(super) now: jiff::Timestamp,
    /// Every message delivered, oldest first.
    pub(super) delivered: Vec<herdr_bus::Message>,
    pub(super) held: Vec<Held>,
    /// The last `Stop` line a run's hook sent, with its call id.
    last_stop: Option<(Signal, String)>,
    /// Each result the `result` tool stored: its task, branches and commit, and how many messages
    /// were delivered before it.
    pub(super) results: Vec<Pushed>,
    /// The commit of each branch in the tasks' worktrees, which only the agent's pushes move.
    worktree: BTreeMap<String, String>,
    /// The branches the daemon cannot read at the next result.
    unread: BTreeSet<String>,
    /// Each head GitHub answered a read with: how many messages were delivered before it, the
    /// pull request's number and the head.
    pub(super) reads: Vec<(usize, u64, String)>,
    /// Each start of a planned task's build, as a new run or the first prompt typed into a run
    /// that carried into it: the task and the hash of its `.priory/plan.md` then.
    pub(super) builds: Vec<(i64, Option<String>)>,
    /// Each task with the approvals it had at its last build start in `builds`.
    built: BTreeSet<(i64, i64)>,
    /// How many plans were requested or edited, which makes each edit's text new.
    plans: u32,
    ids: u128,
    /// The runner this daemon is, in a factory with runners.
    pub(super) runner: Option<&'static str>,
    /// The minute of its last alive message.
    said: Option<i64>,
    /// With `[moves]`, the room of this runner and the offers runner `b` answered.
    pub(super) moving: Option<super::moves::Moving>,
    /// Whether its passes skip the quiet parts, as with `[daemon] skip_quiet`, and what they read.
    pub(super) skip_quiet: bool,
    skips: crate::daemon::skips::Skips,
    /// What the runner did as the claims model's actions, when `PRIORY_SHUFFLE_TRACE` asks.
    pub(super) recorder: Option<super::claims_trace::Recorder>,
    /// The machine's free memory, in GB.
    pub(super) free: u64,
}

impl Drop for Shuffle {
    fn drop(&mut self) {
        clock::set(None);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The consumer the driver reads the log as.
const CONSUMER: &str = "priory";

fn trace<'a>(factory: &'a Factory, runner: Option<&str>) -> Trace<'a> {
    Trace {
        factory,
        revision: None,
        machine: None,
        runner: runner.map(str::to_owned),
        usage: |_, _| None,
    }
}

impl Shuffle {
    pub(super) fn new(case: u64) -> Shuffle {
        Shuffle::on(case, None)
    }

    /// A shuffle whose daemon is `runner` of a factory with runners, on a log that gives back each
    /// message it publishes at once.
    pub(super) fn on(case: u64, runner: Option<&'static str>) -> Shuffle {
        Shuffle::with(case, runner, false)
    }

    /// A shuffle whose daemon is runner `a` of a factory with `[moves]` and a second runner, `b`,
    /// whose messages only the steps send.
    pub(super) fn moving(case: u64) -> Shuffle {
        Shuffle::with(case, Some("a"), true)
    }

    fn with(case: u64, runner: Option<&'static str>, moves: bool) -> Shuffle {
        clock::install();
        let now = jiff::Timestamp::now()
            .round(jiff::Unit::Second)
            .expect("a second rounds");
        clock::set(Some(now));
        let dir = std::env::temp_dir().join(format!(
            "priory-shuffled-{}-{case}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let linux = "platform = { os = \"linux\" }\n";
        let factory = match moves {
            true => "name = \"demo\"\n\n[moves]\n",
            false => "name = \"demo\"\n",
        };
        for (path, text) in [
            ("factory.toml", factory),
            ("agents/implementer/agent.md", AGENT),
            ("workflows/implement.toml", WORKFLOW),
            ("workflows/planned.toml", PLANNED),
            ("triggers/agent-label.toml", TRIGGER),
        ]
        .into_iter()
        .chain(runner.map(|_| ("runners/a.toml", linux)))
        .chain(moves.then_some(("runners/b.toml", linux)))
        {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().expect("a parent")).expect("a folder");
            std::fs::write(file, text).expect("a factory file");
        }
        let factory = priory_factory::rules::validated(&dir).expect("the factory loads");
        std::fs::copy(template(), dir.join("state.db")).expect("the state copies");
        let mut db = state::open_at(&dir.join("state.db")).expect("the state opens");
        // As the daemon's start does, so the queue orders tasks by band.
        state::bands(&mut db, &factory.bands(), None).expect("the bands store");
        if let Some(runner) = runner {
            db.execute("INSERT INTO runner (id, name) VALUES (1, ?1)", [runner])
                .expect("the runner names itself");
        }
        let kit = crate::kit::Fetchers::new(&db, &factory, &dir).expect("the kit loads");
        Shuffle {
            dir,
            factory,
            db,
            kit,
            github: GitHub::default(),
            now,
            delivered: Vec::new(),
            held: Vec::new(),
            last_stop: None,
            results: Vec::new(),
            worktree: BTreeMap::new(),
            unread: BTreeSet::new(),
            reads: Vec::new(),
            builds: Vec::new(),
            built: BTreeSet::new(),
            plans: 0,
            ids: 0,
            runner,
            said: None,
            moving: moves.then(super::moves::Moving::default),
            skip_quiet: false,
            skips: Default::default(),
            recorder: (runner.is_some() && std::env::var_os("PRIORY_SHUFFLE_TRACE").is_some())
                .then(Default::default),
            free: 64,
        }
    }

    pub(super) fn id(&mut self) -> uuid::Uuid {
        self.ids += 1;
        uuid::Uuid::from_u128(self.ids)
    }

    /// The ids of every task, oldest first.
    pub(super) fn tasks(&self) -> Vec<i64> {
        rows(&self.db, "SELECT id FROM tasks ORDER BY id")
    }

    fn task(&self, task: u8) -> Option<i64> {
        let tasks = self.tasks();
        (!tasks.is_empty()).then(|| tasks[usize::from(task) % tasks.len()])
    }

    pub(super) fn live_session(&self, task: i64) -> Option<String> {
        self.db
            .query_row(
                "SELECT session FROM runs WHERE task = ?1 AND ended IS NULL ORDER BY id DESC",
                [task],
                |row| row.get(0),
            )
            .optional()
            .expect("runs read")
    }

    /// The open asks: id, revision and options.
    pub(super) fn open_asks(&self) -> Vec<(i64, i64, Vec<String>)> {
        let mut statement = self
            .db
            .prepare(
                "SELECT id, revision, options FROM asks
                 WHERE answer IS NULL AND withdrawn IS NULL ORDER BY id",
            )
            .expect("asks read");
        statement
            .query_map([], |row| {
                let options: Option<String> = row.get(2)?;
                let options = options
                    .and_then(|options| serde_json::from_str::<Vec<String>>(&options).ok())
                    .unwrap_or_default();
                Ok((row.get(0)?, row.get(1)?, options))
            })
            .expect("asks read")
            .collect::<rusqlite::Result<_>>()
            .expect("asks read")
    }

    /// Delivers `message` as the intake would, at the clock's time, with a fresh id.
    pub(super) fn deliver(&mut self, message: herdr_bus::Message) -> Done {
        let id = self.id();
        let mut message = message.time(self.now);
        message.id = id;
        self.handle(message)
    }

    pub(super) fn handle(&mut self, message: herdr_bus::Message) -> Done {
        self.handle_as(message, Some(CONSUMER))
    }

    /// Handles `message` as the drain does when `consumer` names its reader, or as one handed
    /// again by another way, which only the inbox knows.
    fn handle_as(&mut self, message: herdr_bus::Message, consumer: Option<&str>) -> Done {
        let seen = self
            .db
            .query_row(
                "SELECT 1 FROM inbox WHERE id = ?1",
                [message.id.to_string()],
                |_| Ok(()),
            )
            .optional()
            .expect("inbox read")
            .is_some();
        let read = self.reading(&message, !seen);
        let trace = trace(&self.factory, self.runner);
        match consumer {
            Some(consumer) => {
                state::handle_drained(&mut self.db, consumer, &message, &trace, None)
                    .expect("the message applies");
            }
            None => {
                state::handle(&mut self.db, &message, &trace, None).expect("the message applies");
            }
        }
        self.read(read, &message);
        self.delivered.push(message);
        Done {
            again: seen,
            ..Done::default()
        }
    }

    /// Applies `step`. A pass follows each step but `Again`, `Restart` and `Upgrade`, whose rules
    /// compare the state before and after the step itself.
    pub(super) fn apply(&mut self, step: &Step) -> Done {
        match *step {
            Step::Request { issue } => self.request(u64::from(issue) + 1),
            Step::Result {
                task,
                failed,
                stack,
            } => self.result(task, failed, stack),
            Step::Ask { task } => self.ask(task, true),
            Step::AskOn { task } => self.ask(task, false),
            Step::ApiError { task, error } => self.api_error(task, error),
                        Step::Unread { task, pull } => {
                let Some(at) = self.task(task).and_then(|task| self.github.pick(task, pull)) else {
                    return skipped();
                };
                let branch = self.github.pulls[at].branch.clone();
                match self.unread.insert(branch) {
                    true => Done::default(),
                    false => skipped(),
                }
            }
            Step::Unpushed { task, pull } => {
                let Some(at) = self.task(task).and_then(|task| self.github.pick(task, pull)) else {
                    return skipped();
                };
                let branch = self.github.pulls[at].branch.clone();
                let sha = self.github.commit();
                self.worktree.insert(branch, sha);
                Done::default()
            }
            Step::Push { task, pull } => self.on_pull(task, pull, |github, at| {
                let branch = github.pulls[at].branch.clone();
                github.push(&branch);
                None
            }),
            Step::Green { task, pull, check } => self.check(task, pull, check, "success"),
            Step::Red { task, pull, check } => self.check(task, pull, check, "failure"),
            Step::AllGreen { task, pull } => {
                let first = self.check(task, pull, 0, "success");
                match first.skipped {
                    true => first,
                    false => self.check(task, pull, 1, "success"),
                }
            }
            Step::Cancelled { task, pull, check } => self.check(task, pull, check, "cancelled"),
            Step::Late {
                task,
                pull,
                check,
                red,
            } => self.on_pull(task, pull, |github, at| {
                let heads = &github.pulls[at].heads;
                let older = heads.len().checked_sub(2)?;
                let sha = heads[older].clone();
                let conclusion = if red { "failure" } else { "success" };
                Some(github.conclude(at, &sha, check_name(check), conclusion))
            }),
            Step::Again { back } => {
                let Some(message) = self
                    .delivered
                    .iter()
                    .rev()
                    .nth(usize::from(back) % self.delivered.len().max(1))
                    .cloned()
                else {
                    return skipped();
                };
                self.handle_as(message, None)
            }
            Step::Reread { count } => {
                let count = (usize::from(count) % 4 + 1).min(self.delivered.len());
                if count == 0 {
                    return skipped();
                }
                let read = self.delivered[self.delivered.len() - count..].to_vec();
                let trace = trace(&self.factory, self.runner);
                for message in &read {
                    let handled =
                        state::handle_drained(&mut self.db, CONSUMER, message, &trace, None)
                            .expect("the message applies");
                    assert!(handled.is_none(), "a read handed again handles nothing");
                }
                Done {
                    again: true,
                    ..Done::default()
                }
            }
            Step::Comment { task, pull } => {
                self.on_pull(task, pull, |github, at| Some(github.comment(at)))
            }
            Step::Merge { task, pull } => self.on_pull(task, pull, |github, at| {
                (github.pulls[at].state == State::Open).then(|| github.close(at, true))
            }),
            Step::Close { task, pull } => self.on_pull(task, pull, |github, at| {
                (github.pulls[at].state == State::Open).then(|| github.close(at, false))
            }),
            Step::Elapse { seconds } => {
                let before = self.now;
                self.now += jiff::SignedDuration::from_secs(i64::from(seconds));
                clock::set(Some(self.now));
                self.elapsed(before);
                Done::default()
            }
            Step::HeadRead { fails } => self.head_read(fails, false),
            Step::LateRead => self.head_read(false, true),
            Step::Answer {
                ask,
                option,
                stale,
            } => self.answer(ask, option, stale),
            Step::HeldAnswer {
                ask,
                option,
                seconds,
            } => self.held_answer(ask, option, seconds),
            Step::Undo => self.undo(),
            Step::Dismiss { ask } => self.dismiss(ask),
            Step::Say { task } => self.act(task, json!({ "act": "say", "text": "Merge main in." })),
            Step::Hold { task } => self.act(
                task,
                json!({ "act": "hold", "hold": { "reason": "Wait for the release.", "until": "2 hours" } }),
            ),
            Step::Release { task } => Done {
                released: self.task(task),
                ..self.act(task, json!({ "act": "release" }))
            },
            Step::Planned { approval } => self.planned(approval),
            Step::PlanResult { edit, say } => self.plan_result(edit, say),
            Step::PlanEdit => self.plan_edit(),
            Step::Reopen { task } => {
                let Some(id) = self.task(task) else {
                    return skipped();
                };
                let ended: bool = self
                    .db
                    .query_row(
                        "SELECT state IN ('failed', 'dropped') FROM tasks WHERE id = ?1",
                        [id],
                        |row| row.get(0),
                    )
                    .expect("the task reads");
                // At its model step, or at `approve-pr`, whose new ask shows the says it kept.
                let step = if id % 2 == 0 { "approve-pr" } else { "implement" };
                match ended {
                    true => self.act(task, json!({ "act": "revive", "step": step })),
                    false => skipped(),
                }
            }
            Step::Urgent { issue } => self.request_in(u64::from(issue) + 10, "now"),
            Step::Build { task, gb } => match self.task(task) {
                Some(task) => self.build(task, gb),
                None => skipped(),
            },
            Step::Room { free } => self.room_to(free),
            Step::Restart => self.restart(),
            Step::Upgrade => {
                self.restart();
                self.stop_again()
            }
            Step::Full { on } => self.full(on),
            Step::Want => self.want(),
            Step::Reply { how } => self.reply(how),
        }
    }

    fn request(&mut self, issue: u64) -> Done {
        self.request_in(issue, "today")
    }

    fn request_in(&mut self, issue: u64, band: &str) -> Done {
        let labeled = herdr_bus::Message::new(
            "github.issues.labeled",
            json!({ "repo": REPO, "issue": issue, "label": "agent", "github_id": self.github.id(),
                "baseline": false, "triggers": ["agent-label"] }),
        )
        .subject(format!("{REPO}#{issue}"));
        self.deliver(labeled);
        let source = self.delivered.last().expect("just delivered").id;
        let key = format!("github:{REPO}#{issue}");
        let requested = herdr_bus::Message::new(
            "factory.task.requested",
            json!({ "workflow": "implement", "key": key, "band": band, "lane": null,
                "trigger": "agent-label", "source": source.to_string() }),
        )
        .subject(key);
        self.deliver(requested)
    }

    /// The worktree of task `task` of the planned workflow, the only one Priory reads files in.
    fn worktree_of(&self, task: i64) -> PathBuf {
        self.dir.join("worktrees").join(task.to_string())
    }

    /// The newest task of the planned workflow.
    fn newest_planned(&self) -> Option<i64> {
        self.db
            .query_row(
                "SELECT max(id) FROM tasks WHERE workflow = 'planned'",
                [],
                |row| row.get(0),
            )
            .expect("tasks read")
    }

    /// The hash of `.priory/plan.md` in the worktree of `task`, as an ask's plan stores it.
    pub(super) fn plan_hash(&self, task: i64) -> Option<String> {
        use sha2::{Digest, Sha256};
        let bytes = std::fs::read(self.worktree_of(task).join(".priory/plan.md")).ok()?;
        Some(
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        )
    }

    /// Notes the start of `task`'s build, unless it is a run of the build that the same approvals
    /// started, as after an agent's ask.
    fn built(&mut self, task: i64) {
        let approvals: i64 = self
            .db
            .query_row(
                "SELECT (SELECT count(*) FROM asks WHERE task = ?1 AND kind = 'step'
                   AND answer IS NOT NULL) + (SELECT count(*) FROM plan_carries WHERE task = ?1)",
                [task],
                |row| row.get(0),
            )
            .expect("approvals read");
        if self.built.insert((task, approvals)) {
            self.builds.push((task, self.plan_hash(task)));
        }
    }

    fn planned(&mut self, approval: u8) -> Done {
        self.plans += 1;
        let number = self.plans;
        let mut data = json!({ "workflow": "planned", "key": format!("cli:plan-{number}"),
            "band": "today", "lane": null, "trigger": "cli", "repo": REPO });
        if approval > 0 {
            let folder = self.dir.join("session");
            std::fs::create_dir_all(&folder).expect("a folder");
            let file = format!("plan-{number}.md");
            std::fs::write(folder.join(&file), PLAN).expect("a plan");
            let arguments = json!({ "question": "Build this plan?", "options": APPROVING,
                "recommendation": "Build it", "tradeoff": "None.", "approves": [APPROVING[0]],
                "repo": REPO, "plans": [file] });
            let name = format!("plan-{number}");
            let stored = tools::ask_outside(&mut self.db, &name, &arguments, Some(&folder), &[])
                .expect("the ask stores");
            let Ok(_) = stored else {
                return skipped();
            };
            let ask: i64 = self
                .db
                .query_row("SELECT id FROM asks WHERE name = ?1", [&name], |row| {
                    row.get(0)
                })
                .expect("the ask reads");
            let (by, option) = match approval {
                1 => ("serve", APPROVING[0]),
                2 => ("autopilot", APPROVING[0]),
                _ => ("serve", APPROVING[1]),
            };
            let answer = Called {
                write: Answer {
                    ask,
                    text: option.to_owned(),
                    revision: 1,
                    run: false,
                    by: by.into(),
                    comments: Vec::new(),
                },
                call: None,
            };
            let trace = trace(&self.factory, self.runner);
            let _ = tools::answer(&mut self.db, &answer, &trace, &|_, _| None)
                .expect("the answer applies");
            data["approved_by"] = json!({ "ask": ask });
        }
        let source = herdr_bus::Message::new(
            "priory.task.requested.cli",
            json!({ "text": "Build the widget", "person": "sam", "repo": REPO,
                "time": self.now.to_string() }),
        );
        self.deliver(source);
        data["source"] = json!(
            self.delivered
                .last()
                .expect("just delivered")
                .id
                .to_string()
        );
        let key = data["key"].as_str().expect("a key").to_owned();
        self.deliver(herdr_bus::Message::new("factory.task.requested", data).subject(key))
    }

    /// The newest planned task's plan run writes the plan and sends its result. With `say`, a
    /// person's words join the next step's queued prompt before the daemon's next pass.
    fn plan_result(&mut self, edit: bool, say: bool) -> Done {
        let Some(task) = self.newest_planned() else {
            return skipped();
        };
        if self.live_session(task).is_none() {
            return skipped();
        }
        let at_plan = self
            .db
            .query_row(
                "SELECT step = 'plan' FROM tasks WHERE id = ?1",
                [task],
                |row| row.get::<_, bool>(0),
            )
            .expect("tasks read");
        if !at_plan {
            return skipped();
        }
        // The file is fresh only after its run's start, which the clock may have moved past.
        self.db
            .execute(
                "UPDATE runs SET started = strftime('%Y-%m-%dT%H:%M:%SZ', ?2, 'unixepoch')
                 WHERE task = ?1 AND step = 'plan' AND ended IS NULL",
                rusqlite::params![task, jiff::Timestamp::now().as_second() - 60],
            )
            .expect("the run's start moves");
        let folder = self.worktree_of(task).join(".priory");
        std::fs::create_dir_all(&folder).expect("a folder");
        std::fs::write(folder.join("plan.md"), PLAN).expect("a plan");
        let done = self.result_of(task, false, 1);
        if say {
            let act = json!({ "act": "say", "task": task, "text": "Keep the old name." });
            let act: Act = serde_json::from_value(act).expect("an act line");
            let trace = trace(&self.factory, self.runner);
            let _ = tools::act(&mut self.db, &act, &trace).expect("the act applies");
        }
        if edit {
            self.plan_edit();
        }
        done
    }

    fn plan_edit(&mut self) -> Done {
        let Some(task) = self.newest_planned() else {
            return skipped();
        };
        let plan = self.worktree_of(task).join(".priory/plan.md");
        if !plan.exists() {
            return skipped();
        }
        self.plans += 1;
        let text = format!("{PLAN}- edit {}\n", self.plans);
        std::fs::write(plan, text).expect("an edit");
        Done::default()
    }

    /// The branches of task `task`'s stack of `size`, bottom first, ending with its own.
    fn stack(task: i64, size: u8) -> Vec<String> {
        let own = format!("priory/{task}");
        let mut branches: Vec<String> = (1..size)
            .map(|at| format!("{own}-{}", char::from(b'a' + at - 1)))
            .collect();
        branches.push(own);
        branches
    }

    fn result(&mut self, task: u8, failed: bool, stack: u8) -> Done {
        let Some(task) = self.task(task) else {
            return skipped();
        };
        self.result_of(task, failed, stack)
    }

    fn result_of(&mut self, task: i64, failed: bool, stack: u8) -> Done {
        let Some(session) = self.live_session(task) else {
            return skipped();
        };
        // An agent pushes no branch whose pull request merged.
        let branches: Vec<String> = Self::stack(task, stack)
            .into_iter()
            .filter(|branch| {
                !self.github.pulls.iter().any(|pull| {
                    pull.task == task && &pull.branch == branch && pull.state == State::Merged
                })
            })
            .collect();
        let Some(commit) = branches
            .iter()
            .map(|branch| {
                let sha = self.github.push(branch);
                self.worktree.insert(branch.clone(), sha.clone());
                sha
            })
            .last()
        else {
            return self.stop(session);
        };

        let mut arguments = json!({ "outcome": if failed { "failed" } else { "passed" },
            "summary": "Add the widget\nIt draws a box.", "commit": commit });
        if branches.len() > 1 {
            arguments["branches"] = json!(branches);
        }
        let stored = self.call(&session, "result", arguments).is_ok();
        self.unread.clear();
        if stored {
            self.results.push(Pushed {
                task,
                branches,
                commit,
                after: self.delivered.len(),
                heads: self.worktree.clone(),
            });
        }
        self.stop(session)
    }

    fn ask(&mut self, task: u8, ends: bool) -> Done {
        let Some(task) = self.task(task) else {
            return skipped();
        };
        let Some(session) = self.live_session(task) else {
            return skipped();
        };
        let _ = self.call(
            &session,
            "ask",
            json!({ "question": "Which way should the widget open?", "options": ["left", "right"],
                "recommendation": "left", "tradeoff": "Left is simpler; right matches the mockup.",
                "rationale": "Only the person knows which they prefer." }),
        );
        match ends {
            true => self.stop(session),
            false => Done::default(),
        }
    }

    fn call(&mut self, session: &str, tool: &str, arguments: Value) -> Result<String, String> {
        let trace = trace(&self.factory, self.runner);
        let (worktree, unread) = (&self.worktree, &self.unread);
        let head = |_: &Path, branch: &str| {
            (!unread.contains(branch))
                .then(|| worktree.get(branch).cloned())
                .flatten()
        };
        let call = Call {
            tool: tool.into(),
            session: session.into(),
            arguments,
        };
        tools::call(&mut self.db, &call, &trace, self.kit.current(), &head)
            .expect("the call applies")
            .0
    }

    /// The run's `StopFailure` hook for API error `error`, in place of its `Stop`.
    fn api_error(&mut self, task: u8, error: u8) -> Done {
        let Some(task) = self.task(task) else {
            return skipped();
        };
        let Some(session) = self.live_session(task) else {
            return skipped();
        };
        let errors = ["server_error", "rate_limit", "authentication_failed"];
        let signal = Signal {
            error: Some(errors[usize::from(error) % errors.len()].into()),
            ..hook("StopFailure", &session)
        };
        let call = self.id().to_string();
        self.signal(&signal, &call);
        Done::default()
    }

    /// The run's `Stop` hook, sent with a call id as the hook sends it.
    fn stop(&mut self, session: String) -> Done {
        let signal = hook("Stop", &session);
        let call = self.id().to_string();
        self.signal(&signal, &call);
        self.last_stop = Some((signal, call));
        Done::default()
    }

    fn signal(&mut self, signal: &Signal, call: &str) {
        let trace = trace(&self.factory, self.runner);
        once(&mut self.db, Some(call), |db| {
            let kill = state::signal(db, signal, None, &trace, &|_| false)?;
            Ok(("ok".to_owned(), kill))
        })
        .expect("the hook line applies");
    }

    /// The hook's last line again, as a hook that waited through the swap sends it.
    fn stop_again(&mut self) -> Done {
        let Some((signal, call)) = self.last_stop.take() else {
            return skipped();
        };
        self.signal(&signal, &call);
        self.last_stop = Some((signal, call));
        Done::default()
    }

    /// Runs `event` on pull request `pull` of task `task`, and delivers the message it returns.
    fn on_pull(
        &mut self,
        task: u8,
        pull: u8,
        event: impl FnOnce(&mut GitHub, usize) -> Option<herdr_bus::Message>,
    ) -> Done {
        let Some(task) = self.task(task) else {
            return skipped();
        };
        let Some(at) = self.github.pick(task, pull) else {
            return skipped();
        };
        if self.github.pulls[at].state != State::Open {
            return skipped();
        }
        match event(&mut self.github, at) {
            Some(message) => self.deliver(message),
            None => Done::default(),
        }
    }

    fn check(&mut self, task: u8, pull: u8, check: u8, conclusion: &'static str) -> Done {
        self.on_pull(task, pull, |github, at| {
            let sha = github.pulls[at].head().to_owned();
            Some(github.conclude(at, &sha, check_name(check), conclusion))
        })
    }

    /// Ends the oldest head read: a failure, the pull request's head, or with `late` the head
    /// before it.
    fn head_read(&mut self, fails: bool, late: bool) -> Done {
        let due = crate::head_reads::due(&self.db).expect("head reads read");
        let Some((resource, head, seq)) = due.into_iter().next() else {
            return skipped();
        };
        let pull = self
            .github
            .pulls
            .iter()
            .find(|pull| pull.resource() == resource);
        let before = pull.and_then(|pull| pull.heads.iter().rev().nth(1).cloned());
        if late && before.is_none() {
            return skipped();
        }
        let found = match fails {
            true => Err("GitHub answered 502".to_owned()),
            false => {
                let sha = match before.filter(|_| late) {
                    Some(sha) => sha,
                    None => pull.map_or_else(|| head.clone(), |pull| pull.head().to_owned()),
                };
                if let Some(pull) = pull {
                    self.reads
                        .push((self.delivered.len(), pull.number, sha.clone()));
                }
                let names: Vec<String> = super::github::CHECKS
                    .iter()
                    .filter(|name| {
                        self.github
                            .checks
                            .get(&sha)
                            .is_none_or(|checks| !checks.contains_key(*name))
                    })
                    .map(|name| (*name).to_owned())
                    .collect();
                Ok(crate::head_reads::Head {
                    sha,
                    running: names.len() as u64,
                    names,
                    workflows: None,
                })
            }
        };
        let trace = trace(&self.factory, self.runner);
        crate::head_reads::found(&mut self.db, &trace, (&resource, &head, seq), found)
            .expect("the read applies");
        Done::default()
    }

    /// The open ask `ask` picks, its option `option` and the revision to send.
    fn pick_ask(&self, ask: u8, option: u8) -> Option<(i64, i64, String)> {
        let open = self.open_asks();
        let (id, revision, options) = open.get(usize::from(ask) % open.len().max(1))?.clone();
        let text = match options.is_empty() {
            true => "Go on.".to_owned(),
            false => options[usize::from(option) % options.len()].clone(),
        };
        Some((id, revision, text))
    }

    fn answer(&mut self, ask: u8, option: u8, stale: bool) -> Done {
        let Some((ask, current, text)) = self.pick_ask(ask, option) else {
            return skipped();
        };
        let revision = if stale { current - 1 } else { current };
        let answer = Called {
            write: Answer {
                ask,
                text: text.clone(),
                revision,
                run: false,
                by: "cli".into(),
                comments: Vec::new(),
            },
            call: None,
        };
        let trace = trace(&self.factory, self.runner);
        let github = &self.github;
        let head = |_: &Path, branch: &str| github.branches.get(branch).cloned();
        let reply =
            tools::answer(&mut self.db, &answer, &trace, &head).expect("the answer applies");
        Done {
            answered: Some(Answered {
                ask,
                revision,
                current,
                text,
                reply,
                held: false,
            }),
            ..Done::default()
        }
    }

    fn held_answer(&mut self, ask: u8, option: u8, seconds: u8) -> Done {
        let Some((ask, current, text)) = self.pick_ask(ask, option) else {
            return skipped();
        };
        let call = self.id();
        let held = Called {
            write: HeldAnswer {
                held_answer: Answer {
                    ask,
                    text: text.clone(),
                    revision: current,
                    run: false,
                    by: "serve".into(),
                    comments: Vec::new(),
                },
                hold_ms: u64::from(seconds) * 1000,
            },
            call: Some(call),
        };
        let trace = trace(&self.factory, self.runner);
        let github = &self.github;
        let head = |_: &Path, branch: &str| github.branches.get(branch).cloned();
        let reply =
            tools::undo::hold(&mut self.db, &held, &trace, &head).expect("the hold applies");
        if reply.is_ok() {
            self.held.push(Held { ask, call });
        }
        Done {
            answered: Some(Answered {
                ask,
                revision: current,
                current,
                text,
                reply,
                held: true,
            }),
            ..Done::default()
        }
    }

    fn undo(&mut self) -> Done {
        let Some(Held { ask, call }) = self.held.pop() else {
            return skipped();
        };
        let line = WithdrawLine {
            withdraw_answer: Withdraw { ask, call },
        };
        let _ = tools::undo::withdraw(&mut self.db, &line).expect("the withdraw applies");
        Done::default()
    }

    fn dismiss(&mut self, ask: u8) -> Done {
        let Some((ask, revision, _)) = self.pick_ask(ask, 0) else {
            return skipped();
        };
        let dismiss = Called {
            write: Dismiss {
                dismiss: ask,
                revision: Some(revision),
            },
            call: None,
        };
        let _ = tools::dismiss(&mut self.db, &dismiss, &self.factory).expect("the dismiss applies");
        Done::default()
    }

    fn act(&mut self, task: u8, mut act: Value) -> Done {
        let Some(task) = self.task(task) else {
            return skipped();
        };
        act["task"] = json!(task);
        let act: Act = serde_json::from_value(act).expect("an act line");
        let trace = trace(&self.factory, self.runner);
        let _ = tools::act(&mut self.db, &act, &trace).expect("the act applies");
        Done::default()
    }

    fn restart(&mut self) -> Done {
        self.settle();
        let path = self.dir.join("state.db");
        let reopened = state::open_at(&path).expect("the state opens again");
        self.db = reopened;
        state::uncertain(&self.db).expect("the outbox marks");
        tools::heard_at_start(&mut self.db, &self.factory.workflows).expect("words are marked");
        self.restarted();
        Done::default()
    }

    /// As a runner's daemon does each pass: its tick queues its claims and holds, the flush
    /// publishes them, and it reads them back, until it queues nothing more.
    pub(super) fn relay(&mut self) {
        let Some(me) = self.runner else {
            return;
        };
        for _ in 0..8 {
            self.settle();
            let queued = self.queued_now();
            crate::runners::tick(&mut self.db, me, &self.factory, self.now, &mut self.said)
                .expect("the tick queues");
            self.ticked(queued);
            let log = super::relayed::Relayed::default();
            crate::runners::flush(&self.db, &log).expect("the flush publishes");
            let published = log.0.into_inner();
            self.flushed(&published);
            if published.is_empty() {
                return;
            }
            for message in published {
                self.handle(message);
            }
        }
    }

    /// One daemon pass over what does not need tmux: held answers, timers, queued tasks, the
    /// actions of code steps and the start of each run the queue admits.
    pub(super) fn pass(&mut self) {
        self.relay();
        self.skips.pass(self.skip_quiet, Instant::now());
        self.quiet_parts();
        let trace = trace(&self.factory, self.runner);
        let github = &self.github;
        let head = |_: &Path, branch: &str| github.branches.get(branch).cloned();
        tools::undo::tick(&mut self.db, &trace, &head).expect("held answers apply");
        tools::heard_all(&mut self.db, &trace).expect("heard");
        crate::gauge::time_out(&mut self.db, &trace).expect("gauge");
        crate::api_errors::tick(&mut self.db, &trace).expect("API errors");
        snooze::tick(&mut self.db, &trace).expect("snoozes");
        state::due(&mut self.db, &self.factory, &|_, branch| {
            github.branches.get(branch).cloned()
        })
        .expect("timers");
        tools::enter_queued(&mut self.db, &self.factory).expect("queued tasks enter");
        self.perform();
        self.launch();
        self.type_prompts();
        self.offer();
    }

    /// The parts of a pass that `[daemon] skip_quiet` skips while they have nothing new to read.
    fn quiet_parts(&mut self) {
        let trace = trace(&self.factory, self.runner);
        let (every, now) = (self.factory.desk_repeat(), self.now);
        let dir = self.dir.join("summaries");
        let repeat = |db: &mut Connection| crate::repeat::tick(db, every, now);
        let next = |db: &Connection| crate::repeat::next(db, every, now);
        (self
            .skips
            .run(&mut self.db, "repeat::tick", false, now, repeat, next))
        .expect("repeats");
        let summaries = |db: &mut Connection| summarize(db, &trace, &dir, &mut Vec::new(), None);
        (self
            .skips
            .run(&mut self.db, "summarize", false, now, summaries, |_| {
                Ok(None)
            }))
        .expect("summaries");
    }

    /// Types each queued prompt an idle run may take, as the daemon pastes it in tmux, and the
    /// agent's `UserPromptSubmit` hook confirms it.
    fn type_prompts(&mut self) {
        let trace = trace(&self.factory, self.runner);
        let mut building = Vec::new();
        for _ in 0..8 {
            let Some(found) = state::next_attempt(&self.db, &[]).expect("prompts read") else {
                break;
            };
            let again = crate::plan::carried::retyped(&mut self.db, found.outbox, &self.factory)
                .expect("the carry reads");
            if again != crate::plan::carried::Again::Holds {
                continue;
            }
            let Some(typed) = state::attempt(&mut self.db, &found).expect("the prompt marks")
            else {
                break;
            };
            crate::plan::carried::pasted(&self.db, typed.run, typed.compact)
                .expect("the carry notes");
            let build: Option<i64> = self
                .db
                .query_row(
                    "SELECT runs.task FROM runs JOIN tasks ON tasks.id = runs.task
                     WHERE runs.id = ?1 AND runs.step = 'build' AND tasks.workflow = 'planned'
",
                    [typed.run],
                    |row| row.get(0),
                )
                .optional()
                .expect("runs read");
            let submitted = Signal {
                event: "UserPromptSubmit".into(),
                session: typed.session.clone(),
                prompt: Some(typed.text.clone()),
                ..hook("UserPromptSubmit", &typed.session)
            };
            state::signal(&mut self.db, &submitted, None, &trace, &|_| false)
                .expect("the hook line applies");
            building.extend(build);
        }
        for task in building {
            self.built(task);
        }
    }

    /// Opens the pull requests of each task at `open-pr`, as `open_pr` would on GitHub.
    fn perform(&mut self) {
        let trace = trace(&self.factory, self.runner);
        for due in state::actionable(&self.db, &self.factory.workflows).expect("actions read") {
            let step = self.factory.workflows[&due.workflow]
                .value
                .step(&due.step)
                .expect("a known step");
            if step.action.as_deref() != Some("open-pr") {
                continue;
            }
            let own = format!("priory/{}", due.task);
            let branches = state::last_result(&self.db, due.task)
                .expect("results read")
                .and_then(|described| described.branches)
                .unwrap_or_else(|| vec![own.clone()]);
            let mut stack = Vec::new();
            let mut base = "main".to_owned();
            for branch in &branches {
                let Some(pull) = self.github.open(due.task, branch, &base) else {
                    break;
                };
                stack.push(tools::Stacked {
                    resource: pull.resource(),
                    branch: branch.clone(),
                    base: base.clone(),
                });
                base = branch.clone();
            }
            let done = match stack.len() == branches.len() {
                true => tools::Done {
                    status: "opened",
                    pull_request: stack.last().map(|pull| pull.resource.clone()),
                    commit: self.github.branches.get(&own).cloned(),
                    error: None,
                    stdout: None,
                    stack,
                },
                false => failed("the task's branch has no commit yet".to_owned()),
            };
            tools::performed(&mut self.db, due.task, &due.workflow, step, done, &trace)
                .expect("the action records");
        }
    }

    /// Starts a run for each task the queue admits, as `starts::start` records one.
    fn launch(&mut self) {
        let share = crate::room::Share::of(&self.factory, None);
        let room = Ok(self.room());
        // As the daemon's tick does, a task whose carry check failed waits for the next pass.
        let faulted = std::cell::RefCell::new(std::collections::BTreeSet::new());
        for _ in 0..8 {
            let checking = |admission: &state::Admission| {
                faulted
                    .borrow()
                    .contains(&admission.task)
                    .then(|| crate::plan::carried::FAULTED.to_owned())
            };
            let pass = state::admissible(
                &self.db,
                &self.factory,
                self.runner,
                &share,
                || &room,
                &|_| true,
                &checking,
                &|| None,
            )
            .expect("the queue reads");
            let Some(admission) = pass.admission else {
                return;
            };
            self.settle();
            let queued = self.queued_now();
            if let Some(me) = self.runner
                && crate::runners::cleared(&mut self.db, me, admission.task)
                    .expect("the claim reads")
                    != Some(true)
            {
                self.cleared_as(admission.task, queued);
                self.relay();
                continue;
            }
            let session = match state::resumable(&self.db, admission.task, "implementer")
                .expect("sessions read")
            {
                Some(session) => session,
                None => self.id().to_string(),
            };
            let step = self.factory.workflows[&admission.workflow]
                .value
                .step(&admission.step)
                .expect("a known step");
            // As the daemon's launch does, so an edit since a carried approval asks again.
            let again = crate::plan::carried::recheck(
                &mut self.db,
                admission.task,
                &step.id,
                &self.factory,
            );
            let Ok(again) = again else {
                faulted.borrow_mut().insert(admission.task);
                continue;
            };
            if again != crate::plan::carried::Again::Holds {
                continue;
            }
            let worktree = match admission.workflow.as_str() {
                "planned" => self.worktree_of(admission.task).display().to_string(),
                _ => format!("/nowhere/{}", admission.task),
            };
            let branch = format!("priory/{}", admission.task);
            let prompt = tools::step_prompt(step);
            state::start(
                &mut self.db,
                &state::NewRun {
                    task: admission.task,
                    step: &step.id,
                    agent: "implementer",
                    tmux: &format!("priory-{}", admission.task),
                    session: &session,
                    repo: Some(REPO),
                    branch: Some(&branch),
                    worktree: &worktree,
                    prompt: admission.fresh.then_some(prompt.as_str()),
                    ending: &tools::ending(step),
                    shared: false,
                    definition: "{}",
                    changed: None,
                    lanes: self.factory.lanes(),
                    kit_hash: None,
                    kit_commit: None,
                    debate: None,
                    memories_commit: None,
                    harness: "claude-code",
                    resumes: !admission.fresh,
                    sandbox: None,
                    checkout: None,
                    instructions: None,
                    review: None,
                },
            )
            .expect("the run starts");
            crate::plan::carried::started(&self.db, admission.task).expect("the carry notes");
            if step.id == "build" {
                self.built(admission.task);
            }
            self.on_task("StartRun", admission.task);
            let trace = trace(&self.factory, self.runner);
            state::signal(
                &mut self.db,
                &hook("SessionStart", &session),
                None,
                &trace,
                &|_| false,
            )
            .expect("the hook line applies");
        }
    }
}

/// A new state file, made once in the process, since its schema takes a second to create.
fn template() -> &'static Path {
    static TEMPLATE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("priory-shuffled-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let path = dir.join("template.db");
        let _ = std::fs::remove_file(&path);
        let db = state::open_at(&path).expect("the template opens");
        db.pragma_update(None, "journal_mode", "DELETE")
            .expect("the template leaves WAL");
        path
    })
}

/// A hook line of the run in `session`, with no text.
fn hook(event: &str, session: &str) -> Signal {
    Signal {
        event: event.into(),
        session: session.into(),
        prompt: None,
        message: None,
        transcript: None,
        thread: None,
        source: None,
        error: None,
    }
}

fn skipped() -> Done {
    Done {
        skipped: true,
        ..Done::default()
    }
}

fn check_name(check: u8) -> &'static str {
    super::github::CHECKS[usize::from(check) % super::github::CHECKS.len()]
}

pub(super) fn rows(db: &Connection, sql: &str) -> Vec<i64> {
    let mut statement = db.prepare(sql).expect("a query");
    statement
        .query_map([], |row| row.get(0))
        .expect("a query")
        .collect::<rusqlite::Result<_>>()
        .expect("a query")
}
