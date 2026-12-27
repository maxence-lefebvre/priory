use crate::intake::{self, OUTPUT, TASK_REQUESTED};
use crate::log::{self, Log};
use crate::pre;
use herdr_bus::{Message, Timestamp};
use priory_factory::factory::{
    self, After, Confidence, EventLog, Factory, FilterValue, Hold, Intervention, Pre, Trigger,
};
use priory_factory::filters;
use priory_runtime::script::Cancel;
use serde_json::json;
use std::path::PathBuf;

pub const REQUESTED: &str = "priory.task.requested.cli";
pub const TRIGGER: &str = "cli";

/// How a task can relate to another: it builds on it, fixes what it merged, takes it up after it
/// was dropped or failed, or only relates to it.
pub const RELATIONS: [&str; 4] = ["builds-on", "fixes", "takes-up", "relates"];

/// A relation a request asks its new task to have: `--relates KIND:TASK`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Relation {
    /// `builds-on`, `fixes`, `takes-up` or `relates`.
    pub kind: String,
    /// The other task's id.
    pub task: i64,
}

impl std::str::FromStr for Relation {
    type Err = ();

    /// `KIND:TASK`, such as `builds-on:7`.
    fn from_str(value: &str) -> Result<Self, ()> {
        let (kind, task) = value.split_once(':').ok_or(())?;
        if !RELATIONS.contains(&kind) {
            return Err(());
        }
        let task = task.parse().map_err(drop)?;
        Ok(Relation {
            kind: kind.to_owned(),
            task,
        })
    }
}

/// The ask in which a person approved the plan that a new task may carry over to its approval
/// step: `--approved-by`, resolved against the state file of the machine that requests.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovedBy {
    /// The runner that holds the ask, in a factory of several runners.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// The ask's number on that runner.
    pub ask: i64,
}

impl ApprovedBy {
    /// `RUNNER:ID` or `ID`, as a person writes it. None for an outside ask's name, which only a
    /// state file resolves.
    pub fn parse(named: &str) -> Option<Self> {
        let (runner, ask) = match named.rsplit_once(':') {
            Some((runner, ask)) if !runner.is_empty() => (Some(runner.to_owned()), ask),
            Some(_) => return None,
            None => (None, named),
        };
        let ask = ask.parse().ok().filter(|ask: &i64| *ask > 0)?;
        Some(ApprovedBy { runner, ask })
    }

    /// `RUNNER:ID`, or `ID` alone on a machine with no runners.
    pub fn named(&self) -> String {
        match &self.runner {
            Some(runner) => format!("{runner}:{}", self.ask),
            None => self.ask.to_string(),
        }
    }
}

/// A task request: `priory request`'s flags, or a report pick option's request.
#[derive(Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The workflow the task starts.
    workflow: String,
    /// The task's key, which Priory prefixes with `cli:` unless it names a GitHub issue or pull
    /// request, `github:owner/name#42`.
    key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    band: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lane: Option<String>,
    /// `owner/name`; `triggers/cli.toml`'s `repo` when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hold: Option<Hold>,
    /// The Linear issue the task is about, such as `ENG-7`: its close drops the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tldr: Option<String>,
    /// How the new task relates to existing ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    relates: Vec<Relation>,
    /// Who answers the task's asks; `triggers/cli.toml`'s when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    intervention: Option<Intervention>,
    /// The lowest confidence at which the daemon answers the task's asks; `triggers/cli.toml`'s
    /// when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_answer: Option<Confidence>,
    /// The task's labels, each `key=value`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    labels: Vec<String>,
    /// What the task is about.
    text: String,
    /// A planning task's batch: its issues and its entries' workflow.
    #[serde(skip)]
    batch: Option<crate::events::BatchRequest>,
    /// The outside session that added the task.
    #[serde(skip)]
    session: Option<String>,
    /// Starts a fresh task even when the last task of its subject ended done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    again: bool,
    /// Starts the task even while an active task of another workflow holds its subject.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    alongside: bool,
    /// The tracker items its key or `issue` names, once resolved against the factory.
    #[serde(skip)]
    subjects: Vec<String>,
    /// The ask whose approved plan the task may carry over to its approval step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_by: Option<ApprovedBy>,
    /// What `--approved-by` named, until the CLI resolves it.
    #[serde(skip)]
    approved_named: Option<String>,
}

pub fn parse(args: Vec<String>) -> Option<(PathBuf, Request)> {
    let (mut workflow, mut key, mut band, mut lane, mut repo) = (None, None, None, None, None);
    let (mut tldr, mut intervention, mut auto_answer, mut issue) = (None, None, None, None);
    let (mut reason, mut until, mut if_closed) = (None, None, None);
    let (mut deployed, mut environment, mut then, mut give_up) = (None, None, None, None);
    let (mut after, mut merge, mut relates) = (vec![], vec![], vec![]);
    let (mut labels, mut after_merge) = (vec![], vec![]);
    let (mut blockers, mut again, mut alongside) = (false, false, false);
    let mut stack_on: Option<After> = None;
    let mut approved_named = None;
    let mut positional = vec![];
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            positional.extend(args);
            break;
        }
        let flag = match arg.as_str() {
            "--workflow" => &mut workflow,
            "--key" => &mut key,
            "--band" => &mut band,
            "--lane" => &mut lane,
            "--repo" => &mut repo,
            "--tldr" => &mut tldr,
            "--issue" => &mut issue,
            "--intervention" => &mut intervention,
            "--auto-answer" => &mut auto_answer,
            "--hold" => &mut reason,
            "--approved-by" if approved_named.is_none() => &mut approved_named,
            "--until" if until.is_none() => &mut until,
            "--after" => {
                after.push(args.next()?.parse().ok()?);
                continue;
            }
            "--after-merge" => {
                after_merge.push(args.next()?.parse().ok()?);
                continue;
            }
            "--stack-on" if stack_on.is_none() => {
                stack_on = match args.next()?.parse().ok()? {
                    After::Issue(_) => return None,
                    task => Some(task),
                };
                continue;
            }
            "--merge" => {
                merge.push(args.next().filter(|value| !value.starts_with("--"))?);
                continue;
            }
            "--relates" => {
                relates.push(args.next()?.parse().ok()?);
                continue;
            }
            "--label" => {
                labels.push(args.next().filter(|value| !value.starts_with("--"))?);
                continue;
            }
            "--if-closed" => &mut if_closed,
            "--deployed" if deployed.is_none() => &mut deployed,
            "--environment" if environment.is_none() => &mut environment,
            "--then" if then.is_none() => &mut then,
            "--give-up-days" if give_up.is_none() => &mut give_up,
            "--blockers" => {
                blockers = true;
                continue;
            }
            "--again" => {
                again = true;
                continue;
            }
            "--alongside" => {
                alongside = true;
                continue;
            }
            _ => {
                positional.push(arg);
                continue;
            }
        };
        *flag = Some(args.next().filter(|value| !value.starts_with("--"))?);
    }
    let (dir, text) = dir_and_text(positional)?;
    let deployed = match (deployed, environment) {
        (Some(reference), Some(environment)) => Some(
            priory_factory::factory::Deployed::from_flags(
                &reference,
                environment,
                then.as_deref(),
                give_up.as_deref(),
            )
            .ok()?,
        ),
        (None, None) if then.is_none() && give_up.is_none() => None,
        _ => return None,
    };
    let conditions = until.is_some()
        || !after.is_empty()
        || !after_merge.is_empty()
        || !merge.is_empty()
        || blockers
        || deployed.is_some();
    let hold = match reason {
        Some(reason) => Some(Hold {
            reason,
            until,
            after,
            after_merge,
            merge,
            if_closed,
            blockers,
            parked: false,
            deployed,
            stack_on,
        }),
        None if conditions || if_closed.is_some() => return None,
        None => stack_on.map(|stack_on| Hold {
            reason: format!("stacks on {}", named(&stack_on)),
            stack_on: Some(stack_on),
            ..Hold::default()
        }),
    };
    let request = Request {
        workflow: workflow?,
        key: key?,
        band,
        lane,
        repo,
        hold,
        issue: issue.map(team_upper),
        tldr,
        relates,
        intervention: intervention_of(intervention)?,
        auto_answer: auto_answer_of(auto_answer)?,
        labels,
        text,
        batch: None,
        session: None,
        again,
        alongside,
        subjects: Vec::new(),
        approved_by: None,
        approved_named,
    };
    Some((dir, request))
}

/// The intervention level `--intervention` names, or `None` for an unknown one.
fn intervention_of(level: Option<String>) -> Option<Option<Intervention>> {
    level.map_or(Some(None), |level| {
        serde_json::from_value(json!(level)).ok().map(Some)
    })
}

/// The confidence `--auto-answer` names, or `None` for an unknown one.
fn auto_answer_of(level: Option<String>) -> Option<Option<Confidence>> {
    level.map_or(Some(None), |level| Confidence::parse(&level).map(Some))
}

/// `[DIR] TEXT`, with the factory folder `factory::folder` picks by default.
fn dir_and_text(positional: Vec<String>) -> Option<(PathBuf, String)> {
    match <[String; 1]>::try_from(positional) {
        Ok([text]) => Some((factory::folder(None), text)),
        Err(positional) => {
            let [dir, text] = <[String; 2]>::try_from(positional).ok()?;
            Some((PathBuf::from(dir), text))
        }
    }
}

/// A quick request: `priory add`'s flags, or `POST /api/request`'s body. What it leaves unset
/// comes from the factory's `[request]` table.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Add {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relates: Vec<Relation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intervention: Option<Intervention>,
    /// The outside session that asked for the task through `priory mcp --outside`. Only the
    /// daemon sets it, so neither a flag nor a request body can.
    #[serde(skip)]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_answer: Option<Confidence>,
    /// The task's labels, each `key=value`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// Starts the task even while an active task of another workflow holds its subject.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alongside: bool,
    /// The ask whose approved plan the task may carry over to its approval step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<ApprovedBy>,
    /// What the outside `add` tool's `approvedBy` named, until the daemon resolves it.
    #[serde(skip)]
    pub approved_named: Option<String>,
}

pub fn parse_add(args: Vec<String>) -> Option<(PathBuf, Add)> {
    let (mut workflow, mut band, mut lane, mut repo) = (None, None, None, None);
    let (mut positional, mut relates, mut labels) = (vec![], vec![], vec![]);
    let (mut intervention, mut auto_answer, mut alongside) = (None, None, false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let flag = match arg.as_str() {
            "--alongside" => {
                alongside = true;
                continue;
            }
            "--intervention" => &mut intervention,
            "--auto-answer" => &mut auto_answer,
            "--" => {
                positional.extend(args);
                break;
            }
            "--workflow" => &mut workflow,
            "--band" => &mut band,
            "--lane" => &mut lane,
            "--repo" => &mut repo,
            "--relates" => {
                relates.push(args.next()?.parse().ok()?);
                continue;
            }
            "--label" => {
                labels.push(args.next().filter(|value| !value.starts_with("--"))?);
                continue;
            }
            _ => {
                positional.push(arg);
                continue;
            }
        };
        *flag = Some(args.next().filter(|value| !value.starts_with("--"))?);
    }
    let (dir, text) = dir_and_text(positional)?;
    let add = Add {
        text,
        workflow,
        band,
        lane,
        repo,
        relates,
        intervention: intervention_of(intervention)?,
        session: None,
        auto_answer: auto_answer_of(auto_answer)?,
        labels,
        alongside,
        approved_by: None,
        approved_named: None,
    };
    Some((dir, add))
}

/// Why `add` published nothing.
#[derive(Debug)]
pub enum Refused {
    /// The request does not hold, for the reason given.
    Invalid(String),
    /// The same text already went to the task key given, so the bus dropped it.
    Repeated(String),
}

impl From<String> for Refused {
    fn from(reason: String) -> Self {
        Refused::Invalid(reason)
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Invalid(reason) => f.write_str(reason),
            Refused::Repeated(key) => write!(
                f,
                "{key} already got this exact request, so nothing was added; reword the text to send it again"
            ),
        }
    }
}

/// Publishes `add` as a request, with the factory's defaults for what it leaves unset, under the
/// next free key of the day, `cli:<YYYY-MM-DD>-<n>`, and returns that key.
pub fn add(factory: &Factory, add: &Add) -> Result<String, Refused> {
    added(factory, add, false).map(|published| published.key)
}

/// As `add`, once the `pre` script of `triggers/cli.toml`, if any, let the request through.
pub fn add_screened(factory: &Factory, add: &Add) -> Result<Published, Refused> {
    added(factory, add, true)
}

/// The worker that a run of task `task`, of a wake of the abbot `abbot`, starts, in the abbot's
/// project `project` when the wake's task carries one.
pub struct Worker {
    pub abbot: String,
    pub task: i64,
    pub project: Option<String>,
}

impl Worker {
    /// Makes `request` this worker's, once the abbot's rules allow it: `answers` says whether it
    /// sets `--intervention` or `--auto-answer`. The worker relates to the run's task, so the
    /// wake's later alerts see it still on it, and carries the abbot's label and only the wake's
    /// project label, so it counts against the project's `workers`.
    fn apply(&self, factory: &Factory, request: &mut Request, answers: bool) -> Result<(), String> {
        worker(factory, answers, &request.workflow, &self.abbot)?;
        request.relates.push(Relation {
            kind: "relates".to_owned(),
            task: self.task,
        });
        let project = priory_factory::abbots::projects::LABEL;
        request
            .labels
            .retain(|flag| !flag.starts_with(&format!("{project}=")));
        if let Some(name) = &self.project {
            request.labels.push(format!("{project}={name}"));
        }
        request
            .labels
            .push(format!("{}={}", priory_factory::abbots::LABEL, self.abbot));
        Ok(())
    }
}

/// Why the abbot `id` may not start a worker of `workflow`, if it may not; `answers` says whether
/// the request sets `--intervention` or `--auto-answer`.
fn worker(factory: &Factory, answers: bool, workflow: &str, id: &str) -> Result<(), String> {
    let Some(abbot) = factory.abbots.get(id) else {
        return Err(format!(
            "this run's task belongs to the abbot {id}, which the factory no longer has"
        ));
    };
    if answers {
        return Err(format!(
            "a worker of the abbot {id} takes no --intervention or --auto-answer: its asks reach the person"
        ));
    }
    if !abbot.value.workflows.iter().any(|name| name == workflow) {
        let listed = match abbot.value.workflows.as_slice() {
            [] => "none".to_owned(),
            names => names.join(", "),
        };
        return Err(format!(
            "the abbot {id} starts workers only with its `workflows` ({listed}), not {workflow}"
        ));
    }
    Ok(())
}

/// What a screened request published: its key, how its `pre` script failed when the request went
/// through anyway, and `held by <script>: <question>` when the script asked a person first.
pub struct Published {
    pub key: String,
    pub failed: Option<String>,
    pub held: Option<String>,
}

/// `held by <script>: <question>` for a task request whose `pre` script asked a person first.
fn held(task: &Message) -> Option<String> {
    let pre = &task.data["pre"];
    let question = pre["asked"].as_str()?;
    Some(format!(
        "held by {}: {question}",
        pre["script"].as_str().unwrap_or_default()
    ))
}

fn added(factory: &Factory, add: &Add, screened: bool) -> Result<Published, Refused> {
    prepare(factory, add, screened, None, By::Person(None))?.publish(&Cancel::default())
}

/// A request that passed every check, with the `pre` script that still screens it. It holds no
/// factory, so another thread can publish it.
pub struct Prepared {
    publish: Publish,
    screen: Option<Screen>,
    log: EventLog,
}

/// What a prepared request publishes: a quick request, whose key its text links or the day gives,
/// or a full request's source event and task request under `key`.
enum Publish {
    Quick {
        keys: Vec<String>,
        request: Box<Request>,
        text: String,
        by: By,
    },
    Full {
        key: String,
        source: Box<Message>,
        task: Box<Message>,
    },
}

/// Checks `add` as `add_screened` does when `screened`, and runs no script: `Prepared::publish`
/// runs the `pre` script and publishes. A `worker` takes only a workflow of its abbot's
/// `workflows`, with no `--intervention` or `--auto-answer` (see `Worker::apply`). The source
/// event names `by`.
pub fn prepare(
    factory: &Factory,
    add: &Add,
    screened: bool,
    worker: Option<&Worker>,
    by: By,
) -> Result<Prepared, Refused> {
    let (keys, repos) = linked(factory, &add.text);
    let repo = match &repos[..] {
        [first, rest @ ..] if rest.iter().all(|repo| repo == first) => Some(first.clone()),
        _ => None,
    };
    person_labels(&add.labels)?;
    let mut request = quick(factory, add, repo)?;
    if let Some(worker) = worker {
        let answers = add.intervention.is_some() || add.auto_answer.is_some();
        worker.apply(factory, &mut request, answers)?;
    }
    Ok(Prepared {
        publish: Publish::Quick {
            keys,
            request: Box::new(request),
            text: add.text.clone(),
            by,
        },
        screen: Screen::of(factory, screened),
        log: factory.log().clone(),
    })
}

/// Checks `request` as `priory request` does, for the daemon to publish on behalf of a run of task
/// `task` on `runner`: the source event names that task, as `By::Task`, and its runner, if the
/// factory has runners. A run
/// of an abbot's wake starts its `worker`, as `prepare` does, and no request parks a task.
pub fn prepare_request(
    factory: &Factory,
    request: &Request,
    task: i64,
    runner: Option<&str>,
    worker: Option<&Worker>,
) -> Result<Prepared, Refused> {
    if request.hold.as_ref().is_some_and(|hold| hold.parked) {
        return Err(
            "a request parks no task: no flag of priory request sets `parked`"
                .to_owned()
                .into(),
        );
    }
    person_labels(&request.labels)?;
    let mut request = request.clone();
    if let Some(worker) = worker {
        let answers = request.intervention.is_some() || request.auto_answer.is_some();
        worker.apply(factory, &mut request, answers)?;
    }
    check(factory, &request)?;
    let request = request.resolved(factory);
    let (key, mut source) = sourced(&request, None, &By::Task(task));
    if let Some(runner) = runner {
        source.data["runner"] = json!(runner);
    }
    let task = self::task(&request, &key, &source);
    Ok(Prepared {
        publish: Publish::Full {
            key,
            source: Box::new(source),
            task: Box::new(task),
        },
        screen: Screen::of(factory, true),
        log: factory.log().clone(),
    })
}

impl Prepared {
    /// Runs the `pre` script, if any, then publishes the request, unless `cancel` won first: then
    /// it ends the script and publishes nothing.
    pub fn publish(self, cancel: &Cancel) -> Result<Published, Refused> {
        let Prepared {
            publish: what,
            screen,
            log,
        } = self;
        match what {
            Publish::Quick {
                keys,
                request,
                text,
                by,
            } => {
                let bus = open_log(&log)?;
                if let [key] = &keys[..] {
                    return published_as(&*bus, &request, key, &text, &by, screen.as_ref(), cancel);
                }
                claim_daily(&*bus, &request, "cli", &by, screen.as_ref(), cancel)
            }
            Publish::Full { key, source, task } => {
                let (task, failed) = screened_by(screen.as_ref(), &source, *task, cancel)?;
                let key = task.subject.clone().unwrap_or(key);
                let held = held(&task);
                let bus = open_log(&log)?;
                for message in [&*source, &task] {
                    publish(&*bus, message)?;
                }
                Ok(Published { key, failed, held })
            }
        }
    }
}

/// Publishes `request` under `key`, the one task its text links.
fn published_as(
    bus: &dyn Log,
    request: &Request,
    key: &str,
    text: &str,
    by: &By,
    screen: Option<&Screen>,
    cancel: &Cancel,
) -> Result<Published, Refused> {
    let source = source(
        request,
        key,
        &format!("{REQUESTED}:{}:{key}:{text}", key.len()),
        by,
    );
    let (task, failed) = screened_by(screen, &source, task(request, key, &source), cancel)?;
    // Both ids derive from the text, so the bus keeps the first of each. A task request that
    // takes this call's time is new: an earlier add stopped before it, and this one completes it.
    publish(bus, &source)?;
    let seq = bus
        .publish(OUTPUT, &task)
        .map_err(|error| format!("publish on {OUTPUT}: {error}"))?;
    let stored = bus.message(seq).map_err(|error| error.to_string())?;
    let key = task.subject.clone().unwrap_or_else(|| key.to_owned());
    if stored.message.time != task.time {
        return Err(Refused::Repeated(key));
    }
    let held = held(&task);
    Ok(Published { key, failed, held })
}

/// Publishes `request` under the next free key of the day, `<prefix>:<YYYY-MM-DD>-<n>`, or under
/// the key its `pre` script printed, once.
fn claim_daily(
    bus: &dyn Log,
    request: &Request,
    prefix: &str,
    by: &By,
    screen: Option<&Screen>,
    cancel: &Cancel,
) -> Result<Published, Refused> {
    let today = intake::now()?.to_zoned(jiff::tz::TimeZone::system()).date();
    let first = format!("{prefix}:{today}-1");
    // The script reads the key before one is claimed, so it reads the day's first. Its id names
    // this add's time and text, so each add differs from every other one and from the claimed
    // source, whose id names its key.
    let probe = source(request, &first, "", by);
    let probe = probe.clone().id(intake::id(&format!(
        "{REQUESTED}:add:{prefix}:{}:{}",
        probe.time, request.text
    )));
    let (decided, failed) = screened_by(screen, &probe, task(request, &first, &probe), cancel)?;
    if let Some(printed) = decided.subject.clone().filter(|key| *key != first) {
        if !claim(bus, request, &printed, by, &decided)? {
            return Err(format!("{printed} is taken, so nothing was added").into());
        }
        return Ok(Published {
            key: printed,
            failed,
            held: held(&decided),
        });
    }
    for n in 1.. {
        let key = format!("{prefix}:{today}-{n}");
        if claim(bus, request, &key, by, &decided)? {
            return Ok(Published {
                key,
                failed,
                held: held(&decided),
            });
        }
    }
    unreachable!("a day has a free key")
}

/// `priory batch add`'s flags, or `POST /api/batches`'s body: the issues a batch plans.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub issues: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
}

pub fn parse_batch(args: Vec<String>) -> Option<(PathBuf, Batch)> {
    let (mut repo, mut entries, mut band, mut lane) = (None, None, None, None);
    let mut issues = vec![];
    let mut args = args.into_iter().peekable();
    let dir = match args.peek() {
        Some(dir) if std::path::Path::new(dir).is_dir() => PathBuf::from(args.next()?),
        _ => factory::folder(None),
    };
    while let Some(arg) = args.next() {
        let flag = match arg.as_str() {
            "--repo" => &mut repo,
            "--entries" => &mut entries,
            "--band" => &mut band,
            "--lane" => &mut lane,
            _ if arg.starts_with("--") => return None,
            _ => {
                issues.push(arg);
                continue;
            }
        };
        *flag = Some(args.next().filter(|value| !value.starts_with("--"))?);
    }
    if issues.is_empty() {
        return None;
    }
    let batch = Batch {
        issues,
        repo,
        entries,
        band,
        lane,
    };
    Some((dir, batch))
}

/// Publishes the request of `batch`'s planning task on the factory's `[batch] workflow`, under the
/// next free key of the day, `batch:<YYYY-MM-DD>-<n>`, and returns that key.
pub fn add_batch(factory: &Factory, batch: &Batch) -> Result<String, Refused> {
    let Some(defaults) = factory.batch() else {
        return Err(
            "factory.toml has no [batch] workflow; set one to plan batches"
                .to_owned()
                .into(),
        );
    };
    if factory.runners.len() > 1 {
        return Err(format!(
            "batches need one runner; this factory has {}",
            factory.runners.len()
        )
        .into());
    }
    let mut keys = Vec::new();
    let mut repos = Vec::new();
    for issue in &batch.issues {
        let (key, repo) = issue_key(factory, issue)?;
        if !keys.contains(&key) {
            keys.push(key);
        }
        repos.extend(repo);
    }
    let repo = match &repos[..] {
        [first, rest @ ..] if rest.iter().all(|repo| repo == first) => Some(first.clone()),
        _ => None,
    };
    let entries = batch
        .entries
        .clone()
        .or_else(|| defaults.entries.clone())
        .or_else(|| factory.request().map(|request| request.workflow.clone()))
        .ok_or_else(|| "the batch names no entries workflow; pass --entries, or set entries in factory.toml's [batch] table".to_owned())?;
    if !factory.workflows.contains_key(&entries) {
        return Err(format!("unknown workflow `{entries}`").into());
    }
    let add = Add {
        text: format!("Plan these issues into a batch: {}", keys.join(", ")),
        workflow: Some(defaults.workflow.clone()),
        band: batch.band.clone(),
        lane: batch.lane.clone(),
        repo: batch.repo.clone(),
        relates: Vec::new(),
        intervention: None,
        session: None,
        auto_answer: None,
        labels: Vec::new(),
        alongside: false,
        approved_by: None,
        approved_named: None,
    };
    let mut request = quick(factory, &add, repo)?;
    request.batch = Some(crate::events::BatchRequest {
        issues: keys,
        entries,
    });
    claim_daily(
        &*open(factory)?,
        &request,
        "batch",
        &By::Person(None),
        None,
        &Cancel::default(),
    )
    .map(|published| published.key)
}

/// The task key of `issue`, `ENG-7`, `owner/name#42` or a GitHub or Linear URL, and the
/// repositories it is in.
fn issue_key(factory: &Factory, issue: &str) -> Result<(String, Vec<String>), String> {
    let (keys, repos) = linked(factory, issue);
    if let [key] = &keys[..] {
        return Ok((key.clone(), repos));
    }
    if linear_issue(issue) {
        return Ok((format!("linear:{issue}"), Vec::new()));
    }
    if let Some((repo, number)) = issue.split_once('#')
        && priory_runtime::runtime::check_repo(repo).is_ok()
        && number.parse::<u64>().is_ok()
    {
        return Ok((format!("github:{issue}"), vec![repo.to_owned()]));
    }
    Err(format!(
        "`{issue}` is not an issue: give ENG-7, owner/name#42 or a URL"
    ))
}

/// The task `stack_on` names, as a person reads it: `task 12` or `cli:login`.
fn named(stack_on: &After) -> String {
    match stack_on {
        After::Task(task) => format!("task {task}"),
        After::Issue(key) | After::Key(key) => key.clone(),
    }
}

/// `issue` with its team part uppercased, as Linear writes identifiers: `eng-7` is `ENG-7`.
fn team_upper(issue: String) -> String {
    match issue.split_once('-') {
        Some((team, number)) => format!("{}-{number}", team.to_ascii_uppercase()),
        None => issue,
    }
}

/// Whether `issue` is a Linear identifier, such as `ENG-7`.
fn linear_issue(issue: &str) -> bool {
    issue.split_once('-').is_some_and(|(team, number)| {
        !team.is_empty()
            && team.chars().all(|c| c.is_ascii_alphanumeric())
            && number.parse::<u64>().is_ok()
    })
}

/// Publishes `add` as a request that task `task` made under `key`, with the factory's defaults for
/// what it leaves unset. Only the first request for a key publishes.
pub fn add_to(factory: &Factory, add: &Add, key: &str, task: i64) -> Result<String, Refused> {
    published(factory, &quick(factory, add, None)?, key, 0, By::Task(task))
}

/// As `add_to` after `ended` ended tasks of `key`, with the task created held by `hold` and
/// titled `tldr`.
pub fn add_held(
    factory: &Factory,
    add: &Add,
    key: &str,
    task: i64,
    ended: u64,
    hold: Hold,
    tldr: &str,
) -> Result<String, Refused> {
    let request = Request {
        hold: Some(hold),
        tldr: Some(tldr.to_owned()),
        ..quick(factory, add, None)?
    };
    published(factory, &request, key, ended, By::Task(task))
}

/// As `add_to`, once `ended` tasks with `key` have ended, and from `person` rather than `$USER`.
/// Only the first request for a key and a count of ended tasks publishes, so a key whose task
/// ended takes a new one.
pub fn add_as(
    factory: &Factory,
    add: &Add,
    key: &str,
    ended: u64,
    person: Option<&str>,
) -> Result<String, Refused> {
    let by = By::Person(person.map(str::to_owned));
    published(factory, &quick(factory, add, None)?, key, ended, by)
}

fn published(
    factory: &Factory,
    request: &Request,
    key: &str,
    ended: u64,
    by: By,
) -> Result<String, Refused> {
    let bus = open(factory)?;
    let name = match ended {
        0 => format!("{REQUESTED}:add:{key}"),
        ended => format!("{REQUESTED}:add:{key}:ended:{ended}"),
    };
    let source = source(request, key, &name, &by);
    let seq = bus
        .publish(OUTPUT, &source)
        .map_err(|error| format!("publish on {OUTPUT}: {error}"))?;
    let first = bus.message(seq).map_err(|error| error.to_string())?.message;
    // The task request's id derives from the first source's, so an add that stopped between the
    // two is completed here, and one that did not keeps its task. Its own time tells them apart.
    let task = task(request, key, &first).time(Timestamp::now());
    let seq = bus
        .publish(OUTPUT, &task)
        .map_err(|error| format!("publish on {OUTPUT}: {error}"))?;
    let stored = bus.message(seq).map_err(|error| error.to_string())?;
    if stored.message.time != task.time {
        return Err(Refused::Repeated(key.to_owned()));
    }
    Ok(key.to_owned())
}

/// `add` as a request the factory takes, its repo else `repo`, its workflow and band else the
/// factory's `[request]` defaults.
fn quick(factory: &Factory, add: &Add, repo: Option<String>) -> Result<Request, String> {
    let defaults = factory.request();
    let workflow = add
        .workflow
        .clone()
        .or_else(|| defaults.map(|defaults| defaults.workflow.clone()))
        .ok_or_else(|| "the request names no workflow; pass --workflow, or set workflow in factory.toml's [request] table".to_owned())?;
    let request = Request {
        workflow,
        key: String::new(),
        band: add
            .band
            .clone()
            .or_else(|| defaults.and_then(|defaults| defaults.band.clone())),
        lane: add.lane.clone(),
        repo: add.repo.clone().or(repo),
        hold: None,
        issue: None,
        tldr: None,
        relates: add.relates.clone(),
        intervention: add.intervention,
        auto_answer: add.auto_answer,
        labels: add.labels.clone(),
        text: add.text.clone(),
        batch: None,
        session: add.session.clone(),
        again: false,
        alongside: add.alongside,
        subjects: Vec::new(),
        approved_by: add.approved_by.clone(),
        approved_named: None,
    };
    check(factory, &request)?;
    Ok(request)
}

/// Publishes `request` under `key` unless another request owns the key, with the task request
/// `decided` moved to that key: the key alone names the source event, so the first to publish it
/// owns the key.
fn claim(
    bus: &dyn Log,
    request: &Request,
    key: &str,
    by: &By,
    decided: &Message,
) -> Result<bool, String> {
    let source = source(request, key, &format!("{REQUESTED}:add:{key}"), by);
    let seq = bus
        .publish(OUTPUT, &source)
        .map_err(|error| format!("publish on {OUTPUT}: {error}"))?;
    let stored = bus.message(seq).map_err(|error| error.to_string())?;
    if stored.message.data != source.data {
        return Ok(false);
    }
    let mut task = decided.clone();
    task.data["key"] = json!(key);
    task.data["source"] = json!(source.id.to_string());
    let task = task.id(task_id(&source)).subject(key).time(source.time);
    publish(bus, &task)?;
    Ok(true)
}

/// The task request `task` once the `pre` script of `triggers/cli.toml` ran on it, when
/// `screened`, and how the script failed if it let the request through anyway. Refuses a request
/// the script dropped, before anything is published.
fn screen(
    factory: &Factory,
    screened: bool,
    source: &Message,
    task: Message,
) -> Result<(Message, Option<String>), String> {
    let cancel = Cancel::default();
    screened_by(
        Screen::of(factory, screened).as_ref(),
        source,
        task,
        &cancel,
    )
}

/// The `pre` script of `triggers/cli.toml`, with the factory's folder it runs in and its bands.
struct Screen {
    dir: PathBuf,
    bands: Vec<String>,
    pre: Pre,
}

impl Screen {
    /// The factory's `pre` script for a quick request, when `screened` and the factory has one.
    fn of(factory: &Factory, screened: bool) -> Option<Screen> {
        let pre = factory
            .triggers
            .get(TRIGGER)
            .and_then(|trigger| trigger.value.pre.clone())
            .filter(|_| screened)?;
        Some(Screen {
            dir: factory.dir.clone(),
            bands: factory.bands().into_iter().map(str::to_owned).collect(),
            pre,
        })
    }
}

/// `task` once `screen`'s script let it through, and how the script failed when it went through
/// anyway. `Err` says why the script dropped it, or that `cancel` won before it was published.
fn screened_by(
    screen: Option<&Screen>,
    source: &Message,
    task: Message,
    cancel: &Cancel,
) -> Result<(Message, Option<String>), String> {
    let committed = |screened| match cancel.commit() {
        true => Ok(screened),
        false => Err("stopped before it was published".to_owned()),
    };
    let Some(Screen { dir, bands, pre }) = screen else {
        return committed((task, None));
    };
    let decided = pre::decide(dir, bands, TRIGGER, pre, source, task, cancel);
    if !decided.dropped() {
        return committed((decided.message, decided.failure));
    }
    let data = &decided.message.data;
    let script = data["script"].as_str().unwrap_or_default();
    Err(match (data["reason"].as_str(), data["failed"].as_str()) {
        (_, Some(failed)) => format!("dropped by {script}, which failed: {failed}"),
        (Some(reason), None) => format!("dropped by {script}: {reason}"),
        (None, None) => format!("dropped by {script}"),
    })
}

/// The issues and pull requests that GitHub and Linear URLs in `text` name, as task keys, and the
/// repositories they are in. A Linear issue's repository is that of the Linear trigger of its team.
fn linked(factory: &Factory, text: &str) -> (Vec<String>, Vec<String>) {
    let (mut keys, mut repos) = (Vec::new(), Vec::new());
    for parts in urls(text) {
        match parts[..] {
            ["github.com", owner, name, "issues" | "pull", number, ..]
                if number.parse::<u64>().is_ok() =>
            {
                keys.push(format!("github:{owner}/{name}#{number}"));
                repos.push(format!("{owner}/{name}"));
            }
            ["linear.app", _, "issue", issue, ..] => {
                let team = issue.split('-').next().unwrap_or_default();
                // Every matching trigger's repo counts, so two that disagree set none.
                let matching = factory.triggers.values().filter_map(|trigger| {
                    let trigger = &trigger.value;
                    let filter = trigger.filter.as_ref()?;
                    let linear = trigger.source.starts_with("linear");
                    (linear && filter.get("team").and_then(FilterValue::one) == Some(team))
                        .then(|| trigger.repo.clone())?
                });
                keys.push(format!("linear:{issue}"));
                repos.extend(matching);
            }
            _ => {}
        }
    }
    keys.sort();
    keys.dedup();
    (keys, repos)
}

/// Each `https://` URL in `text`, without its scheme, split on `/`, `#` and `?`.
fn urls(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.match_indices("https://").map(|(at, _)| {
        text[at + "https://".len()..]
            .split(|c: char| c.is_whitespace() || "()<>[]\"'`".contains(c))
            .next()
            .unwrap_or_default()
            .trim_end_matches(['.', ',', ';', ':', '!', '?'])
            .split(['/', '#', '?'])
            .collect()
    })
}

/// The pull requests that GitHub URLs in `text` name, as `github:owner/name#7`.
pub fn pull_requests(text: &str) -> Vec<String> {
    urls(text)
        .filter_map(|parts| match parts[..] {
            ["github.com", owner, name, "pull", number, ..] if number.parse::<u64>().is_ok() => {
                Some(format!("github:{owner}/{name}#{number}"))
            }
            _ => None,
        })
        .collect()
}

impl Request {
    /// The `owner/name` of each pull request its hold's `merge` names by repository.
    pub fn merge_repos(&self) -> Vec<&str> {
        let merges = self.hold.iter().flat_map(|hold| &hold.merge);
        merges
            .filter_map(|merge| merge.split_once('#').map(|(repo, _)| repo))
            .filter(|repo| repo.contains('/'))
            .collect()
    }

    /// How the new task relates to existing ones.
    pub fn relates(&self) -> &[Relation] {
        &self.relates
    }

    /// What `--approved-by` named, before the CLI resolves it.
    pub fn approved_named(&self) -> Option<&str> {
        self.approved_named.as_deref()
    }

    /// The ask whose approved plan the task may carry over.
    pub fn approved_by(&self) -> Option<&ApprovedBy> {
        self.approved_by.as_ref()
    }

    /// Names the ask `approved` resolved to, in place of what `--approved-by` named.
    pub fn approve_by(&mut self, approved: ApprovedBy) {
        self.approved_by = Some(approved);
        self.approved_named = None;
    }

    /// The task's labels, each `key=value`.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// The request with the tracker items its key and `issue` name, such as `linear:ENG-7` for
    /// `--key ENG-7` in a factory that watches team `ENG`.
    fn resolved(&self, factory: &Factory) -> Request {
        let issue = self.issue.as_ref().map(|issue| format!("linear:{issue}"));
        let subjects = [Some(self.key.as_str()), issue.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|key| crate::subjects::resolve(factory, key))
            .collect();
        Request {
            subjects,
            ..self.clone()
        }
    }

    /// What a person who runs the request learns before it publishes: its task key, workflow and
    /// the tracker items it is about, and whether it starts alongside another workflow's task.
    pub fn about(&self, factory: &Factory) -> About {
        let key = self.task_key();
        About {
            subjects: self.resolved(factory).subjects_under(&key),
            key,
            workflow: self.workflow.clone(),
            alongside: self.alongside,
        }
    }

    /// The tracker items the request is about under the task key `key`.
    fn subjects_under(&self, key: &str) -> Vec<String> {
        let mut subjects = self.subjects.clone();
        subjects.extend(crate::subjects::of_key(key));
        subjects.sort();
        subjects.dedup();
        subjects
    }

    /// The new task's key: the given key when it names a GitHub issue or pull request, so the task
    /// subscribes to it, else `cli:` and the given key without a `cli:` of its own.
    pub fn task_key(&self) -> String {
        let github = self
            .key
            .strip_prefix("github:")
            .and_then(|issue| issue.split_once('#'))
            .is_some_and(|(repo, number)| {
                priory_runtime::runtime::check_repo(repo).is_ok() && number.parse::<u64>().is_ok()
            });
        match github {
            true => self.key.clone(),
            false => format!("cli:{}", self.key.strip_prefix("cli:").unwrap_or(&self.key)),
        }
    }

    /// What the request starts, as a person reads it before they trust it: its key, workflow,
    /// repository, who answers its asks, its hold and its text.
    pub fn summary(&self) -> String {
        let repo = self
            .repo
            .as_deref()
            .unwrap_or("the cli trigger's repository");
        let intervention = self
            .intervention
            .map_or("the cli trigger's", |intervention| intervention.as_str());
        let hold = self.hold.as_ref().map_or(String::new(), |hold| {
            format!(
                ", held {}",
                serde_json::to_string(hold).expect("a hold serializes")
            )
        });
        let auto_answer = self.auto_answer.map_or(String::new(), |level| {
            format!(", auto-answer {}", level.as_str())
        });
        format!(
            "task {} in workflow {} on {repo}, {intervention} intervention{auto_answer}{hold}: {}",
            self.task_key(),
            self.workflow,
            self.text
        )
    }
}

/// A request's task key, workflow and tracker items, and whether it passed `--alongside`.
pub struct About {
    pub key: String,
    pub workflow: String,
    pub subjects: Vec<String>,
    pub alongside: bool,
}

/// What `priory add` would request, when its text links one tracker item: `None` otherwise, or
/// when the request does not hold, which publishing then reports.
pub fn add_about(factory: &Factory, add: &Add) -> Option<About> {
    let (keys, repos) = linked(factory, &add.text);
    let [key] = &keys[..] else {
        return None;
    };
    let request = quick(factory, add, repos.into_iter().next()).ok()?;
    Some(About {
        subjects: request.subjects_under(key),
        key: key.clone(),
        workflow: request.workflow,
        alongside: add.alongside,
    })
}

/// Why `factory` refuses `request`, if it does.
pub fn check(factory: &Factory, request: &Request) -> Result<(), String> {
    if !factory.workflows.contains_key(&request.workflow) {
        return Err(format!("unknown workflow `{}`", request.workflow));
    }
    let bands = factory.bands();
    if let Some(band) = request.band.as_deref().filter(|band| !bands.contains(band)) {
        return Err(format!("band `{band}` is not one of {}", bands.join(", ")));
    }
    let trigger = factory.triggers.get(TRIGGER).map(|trigger| &trigger.value);
    if request.intervention == Some(Intervention::HandsOff)
        && trigger.and_then(|trigger| trigger.lead.as_ref()).is_none()
    {
        return Err(
            "--intervention hands-off needs a lead; set lead in triggers/cli.toml".to_owned(),
        );
    }
    if request.auto_answer == Some(Confidence::Low) {
        return Err(
            "--auto-answer low would answer every ask an agent makes: use high or medium"
                .to_owned(),
        );
    }
    labels(&request.labels)?;
    if let Some(issue) = request
        .issue
        .as_deref()
        .filter(|issue| !linear_issue(issue))
    {
        return Err(format!(
            "--issue `{issue}` is not a Linear issue: give one such as ENG-7"
        ));
    }
    let trigger_repo = trigger.and_then(|trigger| trigger.repo.as_ref());
    if request.repo.is_none() && trigger_repo.is_none() {
        return Err(
            "the request names no repo; pass --repo owner/name, or set repo in triggers/cli.toml"
                .to_owned(),
        );
    }
    if let Some(repo) = &request.repo {
        priory_runtime::runtime::check_repo(repo)?;
    }
    Ok(())
}

/// Publishes a parked task request for the open pull request `number` of `trigger`'s repository,
/// titled `title` at `url`, on the trigger's workflow, band and lane, and returns its key. The task
/// runs nothing until a request of a comment or review trigger releases it.
pub fn adopt(
    factory: &Factory,
    name: &str,
    trigger: &Trigger,
    number: u64,
    title: &str,
    url: &str,
) -> Result<String, String> {
    let repo = trigger
        .repo
        .clone()
        .ok_or_else(|| format!("trigger {name} names no repo"))?;
    let request = Request {
        workflow: trigger.workflow.clone(),
        key: format!("github:{repo}#{number}"),
        band: trigger.band.clone(),
        lane: trigger.lane.clone(),
        repo: Some(repo.clone()),
        hold: Some(Hold {
            reason: format!("adopted for trigger {name}"),
            parked: true,
            ..Hold::default()
        }),
        issue: None,
        tldr: Some(title.to_owned()).filter(|title| !title.trim().is_empty()),
        relates: Vec::new(),
        intervention: None,
        auto_answer: None,
        labels: trigger
            .labels
            .iter()
            .flatten()
            .map(|(key, value)| format!("{key}={value}"))
            .collect(),
        text: format!("Adopted {repo}#{number}: {title} {url}"),
        batch: None,
        session: None,
        again: false,
        alongside: false,
        subjects: Vec::new(),
        approved_by: None,
        approved_named: None,
    };
    run(factory, &request, None)?;
    Ok(request.key)
}

/// Publishes `request`. A `nonce`, such as a report pick's id, makes its ids differ from those of
/// the same request without it or with another nonce.
pub fn run(factory: &Factory, request: &Request, nonce: Option<&str>) -> Result<(), String> {
    requested(factory, request, nonce, false).map(|_| ())
}

/// As `run`, once the `pre` script of `triggers/cli.toml`, if any, let the request through.
pub fn run_screened(factory: &Factory, request: &Request) -> Result<Published, String> {
    person_labels(&request.labels)?;
    requested(factory, request, None, true)
}

fn requested(
    factory: &Factory,
    request: &Request,
    nonce: Option<&str>,
    screened: bool,
) -> Result<Published, String> {
    check(factory, request)?;
    let request = &request.resolved(factory);
    let (key, source) = sourced(request, nonce, &By::Person(None));
    let (task, failed) = screen(factory, screened, &source, task(request, &key, &source))?;
    let key = task.subject.clone().unwrap_or(key);
    let held = held(&task);
    let bus = open(factory)?;
    for message in [source, task] {
        publish(&*bus, &message)?;
    }
    Ok(Published { key, failed, held })
}

/// The task key of the resolved `request`, and its source event, whose id a report pick's `nonce`
/// names when it has one.
fn sourced(request: &Request, nonce: Option<&str>, by: &By) -> (String, Message) {
    let key = request.task_key();
    // `--again` sends a new request, though an earlier one had its key and text.
    let again = match request.again {
        true => format!("again:{}:", Timestamp::now()),
        false => String::new(),
    };
    let name = match nonce {
        None => format!("{REQUESTED}:{again}{}:{key}:{}", key.len(), request.text),
        Some(nonce) => format!(
            "{REQUESTED}:pick:{}:{nonce}:{}:{key}:{}",
            nonce.len(),
            key.len(),
            request.text
        ),
    };
    let source = source(request, &key, &name, by);
    (key, source)
}

/// Who a request comes from: a person, named by `$USER` when not given, or a run of a task, through
/// the daemon, so no reader takes it for a person's act.
#[derive(Clone, Debug)]
pub enum By {
    Person(Option<String>),
    Task(i64),
}

/// The source event of `request` under `key`, its id named by `name`, from `by`.
fn source(request: &Request, key: &str, name: &str, by: &By) -> Message {
    let time = Timestamp::now();
    let mut data = json!({
        "text": request.text,
        "time": time.to_string(),
        "repo": request.repo,
    });
    match by {
        By::Person(person) => {
            data["person"] = json!(person.clone().or_else(|| std::env::var("USER").ok()));
        }
        By::Task(task) => {
            data["by"] = json!("daemon");
            data["task"] = json!(task);
        }
    }
    Message::new(REQUESTED, data)
        .id(intake::id(name))
        .subject(key)
        .time(time)
}

/// The task request that follows `source`.
fn task(request: &Request, key: &str, source: &Message) -> Message {
    let mut data = json!({
        "workflow": request.workflow,
        "key": key,
        "band": request.band,
        "lane": request.lane,
        "trigger": TRIGGER,
        "source": source.id.to_string(),
        "repo": request.repo,
    });
    if let Some(hold) = &request.hold {
        data["hold"] = json!(hold);
    }
    if let Some(tldr) = &request.tldr {
        data["tldr"] = json!(tldr);
    }
    if let Some(issue) = &request.issue {
        data["issue"] = json!(issue);
    }
    if !request.relates.is_empty() {
        data["relates"] = json!(request.relates);
    }
    if let Some(intervention) = request.intervention {
        data["intervention"] = json!(intervention);
    }
    if let Some(level) = request.auto_answer {
        data["auto_answer"] = json!(level);
    }
    if let Some(labels) = labels(&request.labels)
        .ok()
        .filter(|labels| !labels.is_empty())
    {
        data["labels"] = json!(labels);
    }
    if let Some(batch) = &request.batch {
        data["batch"] = json!(batch);
    }
    if let Some(session) = &request.session {
        data["session"] = json!(session);
    }
    let subjects = request.subjects_under(key);
    if !subjects.is_empty() {
        data["subjects"] = json!(subjects);
    }
    if request.again {
        data["again"] = json!(true);
    }
    if request.alongside {
        data["alongside"] = json!(true);
    }
    if let Some(approved_by) = &request.approved_by {
        data["approved_by"] = json!(approved_by);
    }
    Message::new(TASK_REQUESTED, data)
        .id(task_id(source))
        .subject(key)
        .time(source.time)
}

/// The id of the task request that follows `source`.
fn task_id(source: &Message) -> herdr_bus::Uuid {
    intake::id(&format!("{TASK_REQUESTED}:{TRIGGER}:{}", source.id))
}

/// `--label key=value` flags as labels, or why one is not a label or a key is given twice.
pub fn labels(flags: &[String]) -> Result<filters::Labels, String> {
    let mut labels = filters::Labels::new();
    for flag in flags {
        let (key, value) = filters::parse_label(flag)?;
        if labels.insert(key.clone(), value).is_some() {
            return Err(format!("--label {key} is given twice"));
        }
    }
    Ok(labels)
}

/// As `labels`, for flags a person typed: it refuses the `abbot` key, which only an abbot's own
/// triggers set, so no other task lands on an abbot's page.
pub fn person_labels(flags: &[String]) -> Result<filters::Labels, String> {
    let labels = labels(flags)?;
    if labels.contains_key(priory_factory::abbots::LABEL) {
        return Err(format!(
            "--label {} is reserved: only an abbot's own triggers set it",
            priory_factory::abbots::LABEL
        ));
    }
    Ok(labels)
}

pub(crate) fn open(factory: &Factory) -> Result<Box<dyn Log>, String> {
    open_log(factory.log())
}

pub(crate) fn open_log(log: &EventLog) -> Result<Box<dyn Log>, String> {
    let bus = log::open(log).map_err(|error| error.to_string())?;
    bus.declare(&intake::output())
        .map_err(|error| error.to_string())?;
    Ok(bus)
}

pub(crate) fn publish(bus: &dyn Log, message: &Message) -> Result<(), String> {
    bus.publish(OUTPUT, message)
        .map(|_| ())
        .map_err(|error| format!("publish on {OUTPUT}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn only_a_persons_labels_refuse_the_abbot_key() {
        let flags = ["abbot=bonjour".to_owned()];

        // `adopt` carries a trigger's labels through `labels`, so its stamp stays.
        assert_eq!(labels(&flags).unwrap()["abbot"], "bonjour");
        assert_eq!(
            person_labels(&flags).unwrap_err(),
            "--label abbot is reserved: only an abbot's own triggers set it"
        );
    }

    fn arguments() -> impl Strategy<Value = Vec<String>> {
        let word = prop_oneof![
            Just("--workflow".to_owned()),
            Just("--key".to_owned()),
            Just("--issue".to_owned()),
            Just("--hold".to_owned()),
            Just("--until".to_owned()),
            Just("--after".to_owned()),
            Just("--after-merge".to_owned()),
            Just("--stack-on".to_owned()),
            Just("--merge".to_owned()),
            Just("--relates".to_owned()),
            Just("--if-closed".to_owned()),
            Just("--intervention".to_owned()),
            Just("--auto-answer".to_owned()),
            Just("--blockers".to_owned()),
            Just("--".to_owned()),
            Just("99999999999999999999".to_owned()),
            "\\PC{0,30}",
            "[a-z./#:-]{0,3000}",
        ];
        proptest::collection::vec(word, 0..12)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn command_line_arguments_parse_or_are_refused_without_panicking(args in arguments()) {
            let _ = parse(args.clone());
            let _ = parse_add(args);
        }

        #[test]
        fn urls_in_any_text_are_read_without_panicking(
            text in prop_oneof![
                "\\PC{0,300}",
                "(https://|github.com|/pull/|/issues/|linear.app|/issue/|[0-9]|[ .,;:!?#()<>\\[\\]\"'`/é💥]){0,60}",
            ],
        ) {
            pull_requests(&text);
            linked(&Factory::default(), &text);
        }
    }

    #[test]
    fn a_key_given_with_its_cli_prefix_keeps_one_prefix() {
        for key in ["cli:OPS-12", "OPS-12"] {
            let (_, request) = parse(
                ["--workflow", "w", "--key", key, "Fix it"]
                    .map(str::to_owned)
                    .to_vec(),
            )
            .unwrap();

            assert_eq!(request.task_key(), "cli:OPS-12", "{key}");
        }
    }

    #[test]
    fn a_runs_request_that_parks_its_task_is_refused() {
        // A run can write the socket line itself, with a field no flag of `priory request` sets.
        let request: Request = serde_json::from_value(json!({
            "workflow": "w", "key": "parked", "text": "Park it.",
            "hold": { "reason": "parked", "parked": true },
        }))
        .unwrap();
        let (factory, _) = factory::load(std::path::Path::new("/nonexistent-factory"));

        let refused = match prepare_request(&factory, &request, 1, None, None) {
            Ok(_) => panic!("a parked request was prepared"),
            Err(refused) => refused.to_string(),
        };

        assert_eq!(
            refused,
            "a request parks no task: no flag of priory request sets `parked`"
        );
    }

    #[test]
    fn the_issue_flag_reaches_the_task_request_and_only_a_linear_identifier_is_one() {
        let args = [
            "--workflow",
            "w",
            "--key",
            "OPS-12",
            "--issue",
            "ENG-7",
            "Fix it",
        ];
        let (_, request) = parse(args.map(str::to_owned).to_vec()).unwrap();
        let source = source(&request, &request.task_key(), "name", &By::Person(None));

        let task = task(&request, &request.task_key(), &source);

        assert_eq!(task.data["key"], "cli:OPS-12");
        assert_eq!(task.data["issue"], "ENG-7");
        let mut lower = args.map(str::to_owned).to_vec();
        lower[5] = "eng-7".to_owned();
        let (_, request) = parse(lower).unwrap();
        assert_eq!(request.issue.as_deref(), Some("ENG-7"));
        assert!(linear_issue("ENG-7"));
        for issue in ["eng 7", "ENG-", "-7", "owner/name#7", "ENG-7a"] {
            assert!(!linear_issue(issue), "{issue}");
        }
    }
}
