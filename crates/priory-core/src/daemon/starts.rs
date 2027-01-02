use super::*;
use crate::plan_usage::pick::Chosen;

/// The workflow whose sandbox a run of `task` starts in: its own, or, for a lead or an investigator
/// task, that of the task it serves, since its prompt holds that task's agent's words. The inner
/// error blocks the task: a helper whose served task is unknown never starts unjailed.
/// Whether this runner can start a jail, and one with no network of its own, from the probes at
/// start or at the reload that first needed each.
pub(super) struct Jailing {
    pub(super) shared: Result<(), String>,
    pub(super) networked: Result<(), String>,
}

impl Default for Jailing {
    fn default() -> Self {
        Jailing {
            shared: Ok(()),
            networked: Ok(()),
        }
    }
}

fn jailing_workflow(db: &Connection, helper: i64) -> rusqlite::Result<Result<String, String>> {
    let mut task = helper;
    loop {
        let served: Option<(Option<i64>, bool)> = db
            .query_row(
                "SELECT task, 1 FROM consults WHERE investigation = ?1
                 UNION ALL
                 SELECT CASE json_type(inbox.data, '$.task')
                   WHEN 'integer' THEN json_extract(inbox.data, '$.task') END, 0
                 FROM tasks JOIN inbox ON inbox.id = tasks.source
                 WHERE tasks.id = ?1 AND tasks.trigger = ?2 AND inbox.type = 'priory.ask.routed'",
                rusqlite::params![task, tools::LEAD_TRIGGER],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match served {
            // A person's consult serves no task: its investigator starts in its own workflow's.
            None | Some((None, true)) => break,
            // A served task is inserted before its helper, so each step goes to a lower id and ends.
            Some((Some(served), _)) if served < task => task = served,
            Some(_) => {
                return Ok(Err(format!(
                    "task {helper} serves a task its routed ask does not name, so its sandbox is unknown"
                )));
            }
        }
    }
    let workflow = db
        .query_row("SELECT workflow FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(workflow.ok_or(format!(
        "task {helper} serves task {task}, which is gone, so its sandbox is unknown"
    )))
}

/// Whether the kept run `held` started with the kit a new run of its agent would get now.
pub(super) fn kept_kit(
    db: &Connection,
    factory: &Factory,
    kit: crate::kit::Current<'_>,
    held: &crate::kept::Held,
) -> rusqlite::Result<bool> {
    let agent = held
        .agent
        .as_ref()
        .and_then(|name| factory.agents.get(name));
    let candidates = crate::memories::layer(db, Some(held.task))?;
    let step = factory
        .workflows
        .get(&held.workflow)
        .and_then(|workflow| workflow.value.step(&held.step));
    let named = agent.and_then(|agent| match step {
        Some(step) => step.named_skills(&agent.value),
        None => agent.value.skills.as_deref(),
    });
    let sources = crate::kit::sources(factory, kit, &candidates, named);
    Ok(sources.hash() == held.kit_hash)
}

/// Starts a run for `admission`. The outer error stops the daemon; the inner one blocks the task.
#[allow(clippy::too_many_arguments)]
pub(super) fn start(
    db: &mut Connection,
    trace: &crate::trace::Trace,
    runner: Option<&str>,
    home: &Path,
    scope: &[String],
    jailing: &Jailing,
    admission: &Admission,
    recipes: &mut crate::recipe::Running,
    making: &mut super::making::Making,
    probes: &mut crate::connectors::Probes,
    kit: crate::kit::Current<'_>,
    attaching: &mut Vec<crate::attach::Attaching>,
    waited: &mut std::collections::BTreeMap<i64, String>,
) -> Result<Result<(), String>, Error> {
    let factory = trace.factory;
    let step = factory.workflows[&admission.workflow]
        .value
        .step(&admission.step)
        .expect("admissible checked the step");
    let jailed_by = match jailing_workflow(db, admission.task)? {
        Ok(workflow) => workflow,
        Err(reason) => return Ok(Err(reason)),
    };
    // A helper whose served workflow is gone cannot tell whether that workflow was jailed.
    if !factory.workflows.contains_key(&jailed_by) {
        return Ok(Err(format!(
            "task {} serves a task of workflow {jailed_by}, which the factory no longer has",
            admission.task
        )));
    }
    let sandbox = factory.sandbox_of(&jailed_by);
    if let Some((name, sandbox)) = sandbox {
        let can = match sandbox.network {
            Some(_) => jailing.shared.as_ref().and(jailing.networked.as_ref()),
            None => jailing.shared.as_ref(),
        };
        if let Err(why) = can {
            return Ok(Err(format!(
                "workflow {jailed_by} needs sandbox {name}, and this runner cannot start bubblewrap: {why}"
            )));
        }
    }
    let jail = sandbox.map(|(_, sandbox)| priory_runtime::jail::Jail {
        read: sandbox.read.clone(),
        write: sandbox.write.clone(),
        env: sandbox.env.clone(),
        network: sandbox.network.clone(),
    });
    let speaker = match &step.debate {
        Some(debate) => Some(crate::debate::speaker_of(db, admission.task, step, debate)?),
        None => None,
    };
    let Some((name, agent)) = speaker
        .as_ref()
        .or(step.agent.as_ref())
        .and_then(|name| Some((name, factory.agents.get(name)?)))
    else {
        return Ok(Err(format!("step {} names no known agent", step.id)));
    };
    let candidates = crate::memories::layer(db, Some(admission.task))?;
    let named = step.named_skills(&agent.value);
    let sources = crate::kit::sources(factory, kit, &candidates, named);
    let repo = repo_of(factory, &admission.trigger, admission.repo.as_deref());
    let consulted = admission.trigger == crate::consult::TRIGGER;
    let (worktree, branch, head, base) = if consulted {
        match runtime::consult_folder(home, admission.task) {
            Ok(folder) => (folder, None, None, None),
            Err(reason) => return Ok(Err(reason)),
        }
    } else {
        let Some(repo) = repo else {
            return Ok(Err(format!("task {} names no repo", admission.task)));
        };
        let running = (&mut *recipes, &mut *making);
        match worktree_of(db, trace, runner, home, admission, running, repo, name)? {
            Ok(Some(Worktree { path, branch, base })) => {
                let head = runtime::head(&path, &branch);
                (path, Some(branch), head, base)
            }
            Ok(None) => return Ok(Ok(())),
            Err(reason) => return Ok(Err(reason)),
        }
    };
    if !tools::approved(db, admission.task, step, head.as_deref())? {
        return Ok(Ok(()));
    }
    let staged = admission.staged || factory.staged(&admission.trigger);
    if crate::cloud::is_cloud(&agent.value) {
        let (Some(repo), Some(branch)) = (repo, branch) else {
            return Ok(Err(format!(
                "step {} runs in no worktree, and a cloud run needs one",
                step.id
            )));
        };
        if state::replaying(db)? {
            return Ok(Err(format!(
                "a replay starts no cloud session, and step {} needs one",
                step.id
            )));
        }
        if staged {
            return Ok(Err(format!(
                "staged: step {} pushes the task's branch to GitHub, so its cloud run did not start",
                step.id
            )));
        }
        if !factory.cloud_repo(repo) {
            return Ok(Err(format!(
                "a cloud run pushes {branch} to GitHub before a person approves it, so it needs [repos.\"{repo}\"] cloud = true in factory.toml"
            )));
        }
        let reused = crate::cloud::reused(db, admission.task, &step.id, name)?;
        if reused.is_none()
            && let Some(reason) = crate::cloud::spent(db, factory, admission.task)?
        {
            return Ok(Err(reason));
        }
        let chosen = match cloud_account(db, factory, &agent.value, reused.as_deref())? {
            Ok(chosen) => chosen,
            Err(why) => {
                let reason = format!("waits: {why}");
                set_reason(db, admission.task, &reason)?;
                waited.insert(admission.task, reason);
                return Ok(Ok(()));
            }
        };
        if let Some((sandbox, _)) = sandbox {
            return Ok(Err(format!(
                "workflow {jailed_by} needs sandbox {sandbox}, and a cloud run cannot be jailed"
            )));
        }
        let head = match priory_runtime::cloud::clean_head(&worktree, &branch) {
            Ok(head) => head,
            Err(reason) if runtime::timed_out(&reason) => {
                return Ok(crate::cloud::slow(admission.task, &reason));
            }
            Err(reason) => return Ok(Err(reason)),
        };
        if let Some((parent, started)) = parent_branch(db, admission.task)? {
            match priory_runtime::cloud::holds_unpushed(&worktree, &head, &parent, &started) {
                Ok(false) => {}
                Ok(true) => {
                    return Ok(Err(format!(
                        "{branch} holds commits of {parent} that are not on origin, and a cloud run would push them. Push them to {parent}, or rebase {branch} onto a branch that is on origin, then resume the task"
                    )));
                }
                Err(reason) if runtime::timed_out(&reason) => {
                    return Ok(crate::cloud::slow(admission.task, &reason));
                }
                Err(reason) => return Ok(Err(reason)),
            }
        }
        crate::cloud::checked(admission.task);
        // Preparing the worktree takes time, in which a filter's window can open or a person claim the key.
        if state::filtered(db, factory, runner, admission.task)?.is_some()
            || crate::person_claims::waits(db, admission.task)?.is_some()
        {
            return Ok(Ok(()));
        }
        let session = uuid::Uuid::new_v4().to_string();
        let definition = definition(factory, &agent.value, &sources).to_string();
        missing_skills(name, &sources);
        let run = state::start(
            db,
            &NewRun {
                task: admission.task,
                step: &step.id,
                agent: name,
                tmux: &crate::cloud::tmux(admission.task),
                session: &session,
                repo: Some(repo),
                branch: Some(&branch),
                worktree: &worktree.to_string_lossy(),
                prompt: None,
                ending: &tools::ending(step),
                shared: false,
                definition: &definition,
                changed: None,
                lanes: factory.lanes(),
                kit_hash: sources.hash().as_deref(),
                kit_commit: sources.commit,
                debate: None,
                memories_commit: sources.memories_commit,
                harness: agent.value.harness.name(),
                resumes: false,
                sandbox: None,
                checkout: None,
                instructions: None,
                review: None,
                account: (!chosen.main())
                    .then_some((chosen.name.as_str(), chosen.identity.as_deref())),
            },
        )?;
        // `claude --cloud` shows Claude's trust dialog in a folder it does not trust.
        if factory.trust_worktrees() && factory.names_repo(repo) {
            let grants = priory_runtime::trust::grant_cloud(home, repo, chosen.dir.as_deref());
            let tx = db.transaction()?;
            for grant in &grants {
                crate::trace::trusted(&tx, trace, run, crate::cloud::HARNESS, grant, None)?;
            }
            tx.commit()?;
        }
        let private = factory.private().cloned();
        let screen = {
            let (worktree, repo) = (worktree.clone(), repo.to_owned());
            let head = head.clone();
            move || match private {
                Some(private) => {
                    crate::private::screen_push(&private, &worktree, &repo, &head, base.as_deref())
                }
                None => Ok(()),
            }
        };
        let start = priory_runtime::cloud::Start {
            tmux: crate::cloud::tmux(admission.task),
            home: home.to_path_buf(),
            repo: repo.to_owned(),
            worktree,
            branch,
            head,
            prompt: factory.prompt(&agent.value),
            account: chosen
                .dir
                .clone()
                .zip(chosen.cloud_environment.clone())
                .filter(|_| reused.is_none())
                .map(|(dir, environment)| priory_runtime::cloud::Account { dir, environment }),
            session: reused,
            env: crate::cloud::account_env(factory, chosen.dir.as_deref()),
        };
        let gateway = factory.cloud_gateway().is_some();
        crate::cloud::dispatch(
            db,
            step,
            run,
            admission.task,
            &session,
            start,
            gateway,
            screen,
        )?;
        return Ok(Ok(()));
    }
    let turn = match &step.debate {
        Some(debate) => Some(crate::debate::turn(
            db,
            admission.task,
            step,
            debate,
            head.as_deref(),
        )?),
        None => None,
    };
    let servers = match servers(name, &agent.value, &worktree) {
        Ok(servers) => servers,
        Err(reason) => return Ok(Err(reason)),
    };
    // A staged irreversible run holds the `[staged]` secrets in place of its agent's own.
    let staged_secrets = factory
        .staged_secrets()
        .filter(|_| staged && step.effect == factory::Effect::Irreversible);
    let confined = staged_secrets.is_some();
    let resolved = match staged_secrets {
        Some(named) => crate::secrets::resolve(factory, "staged", Some(named), repo),
        None => crate::secrets::resolve(
            factory,
            &format!("agent {name}"),
            agent.value.secrets.as_deref(),
            repo,
        ),
    };
    let secrets = match resolved {
        Ok(secrets) => secrets,
        Err(reason) => return Ok(Err(reason)),
    };
    // Preparing the worktree takes time, in which a filter's window can open or a person claim the key.
    if state::filtered(db, factory, runner, admission.task)?.is_some()
        || crate::person_claims::waits(db, admission.task)?.is_some()
    {
        return Ok(Ok(()));
    }
    let detached = step.checkout == factory::Checkout::Detached;
    let shared = matches!(agent.value.session, Session::Shared) && !detached;
    let definition = definition(factory, &agent.value, &sources);
    let (resumed, changed) = crate::starts::resumed(
        db,
        admission.task,
        step,
        (name, &agent.value),
        turn.as_ref().map(|turn| turn.resume.clone()),
        |session| {
            Ok(state::definition(db, session)?.and_then(|stored| changed(&stored, &definition)))
        },
    )?;
    let resume = crate::starts::resume_of(db, resumed.as_deref(), &agent.value.harness)?;
    // A session the harness cannot resume, such as one of another harness, starts again.
    let session = resumed
        .filter(|_| resume.is_some())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let account = match account(db, factory, agent, resume.is_some(), &session)? {
        Ok(account) => account,
        // The queue asked the same account, so only a change in between lands here. The task
        // stays out of the rest of the pass, or the pass would admit it again and again.
        Err(why) => {
            let reason = format!("waits: {why}");
            set_reason(db, admission.task, &reason)?;
            waited.insert(admission.task, reason);
            return Ok(Ok(()));
        }
    };
    let account_dir = account.as_ref().and_then(|chosen| chosen.dir.as_deref());
    if !servers.connectors.is_empty() {
        let asked = crate::connectors::Account {
            name: account
                .as_ref()
                .map_or(crate::plan_usage::accounts::MAIN, |chosen| &chosen.name),
            dir: account_dir,
        };
        let env = crate::secrets::daemon_env(factory);
        let wanted = (name.as_str(), agent.value.connectors.as_slice());
        match probes.before_run(
            admission.task,
            wanted,
            (asked, resume.is_none()),
            home,
            &env,
        ) {
            crate::connectors::Before::Go => {}
            crate::connectors::Before::Waits => {
                crate::state::set_reason(&*db, admission.task, crate::connectors::CHECKING)?;
                return Ok(Ok(()));
            }
            crate::connectors::Before::Skipped(why) => {
                let reason = format!("waits: {why}");
                set_reason(db, admission.task, &reason)?;
                waited.insert(admission.task, reason);
                return Ok(Ok(()));
            }
            crate::connectors::Before::Blocked(reason) => return Ok(Err(reason)),
        }
    }
    let tmux = format!("priory-{}", admission.task);
    // The new run will be the task's only live one, so a session of this name is an ended run's
    // agent. The task waits while tmux gives no answer to its kill, and blocks when the session
    // whose kill got no answer still exists.
    runtime::kill(&tmux);
    if runtime::unanswered() {
        set_reason(db, admission.task, super::tending::UNANSWERED)?;
        return Ok(Ok(()));
    }
    if let Some(left) = runtime::kill_left(&tmux) {
        return Ok(Err(format!(
            "an ended run's agent may still run in tmux session {tmux}, whose kill got no answer: \
             resume the task after {}s, when Priory kills that session again",
            left.as_secs().max(1)
        )));
    }
    let review = match (detached, head.as_deref()) {
        (false, _) => None,
        (true, None) => {
            return Ok(Err(format!(
                "step {} checks out the head of {}, which Priory cannot read",
                step.id,
                branch.as_deref().unwrap_or("no branch")
            )));
        }
        (true, Some(head)) => Some(review(db, admission.task, &worktree, head)?),
    };
    let prompt = match &turn {
        Some(turn) => turn.prompt.clone(),
        None => tools::step_prompt(step),
    };
    let prompt = match stacked_line(db, admission.task)?.filter(|_| turn.is_none()) {
        Some(line) if admission.fresh => format!("{line}\n{prompt}"),
        _ => prompt,
    };
    let instructions = match detached {
        true => {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
            Some(tools::entry_prompt(&tx, admission.task, step)?)
        }
        false => None,
    };
    let (session, checkout) = match (head.as_deref().filter(|_| detached), repo) {
        (Some(head), Some(repo)) => match making.checkout(admission.task, head) {
            Some(Ok((session, path))) => (session, Some(path)),
            Some(Err(reason)) => {
                return Ok(Err(format!(
                    "step {} cannot check out {head}: {reason}",
                    step.id
                )));
            }
            None => {
                let (home, repo, made) = (home.to_owned(), repo.to_owned(), session.clone());
                let checked = head.to_owned();
                let make = move || runtime::checkout(&home, &repo, &made, &checked);
                making.begin_checkout(db, admission.task, name, (head, &session), make)?;
                return Ok(Ok(()));
            }
        },
        _ => (session, None),
    };
    missing_skills(name, &sources);
    let run = state::start(
        db,
        &NewRun {
            task: admission.task,
            step: &step.id,
            agent: name,
            tmux: &tmux,
            session: &session,
            repo,
            branch: branch.as_deref(),
            worktree: &worktree.to_string_lossy(),
            prompt: (admission.fresh || turn.is_some()).then_some(prompt.as_str()),
            ending: &tools::ending(step),
            shared,
            definition: &definition.to_string(),
            changed: changed.filter(|_| resume.is_some()).as_deref(),
            lanes: factory.lanes(),
            kit_hash: sources.hash().as_deref(),
            kit_commit: sources.commit,
            debate: turn.as_ref().map(|turn| turn.debate),
            memories_commit: sources.memories_commit,
            harness: agent.value.harness.name(),
            resumes: resume.is_some(),
            sandbox: sandbox.map(|(name, _)| name),
            checkout: checkout.as_deref().and_then(Path::to_str),
            instructions: instructions.as_deref(),
            review: review.as_deref(),
            account: account
                .as_ref()
                .filter(|chosen| !chosen.main())
                .map(|chosen| (chosen.name.as_str(), chosen.identity.as_deref())),
        },
    )?;
    let dir = checkout.as_deref().unwrap_or(&worktree);
    let first = match agent.value.harness {
        Harness::Codex => state::claim(db, run)?.map(|text| runtime::typable(&text)),
        Harness::ClaudeCode | Harness::ClaudeCloud => None,
    };
    // The agent reaches the factory's own scripts, such as a starter's `bin/`, through this.
    let factory_dir = format!(
        "PRIORY_FACTORY={}",
        std::path::absolute(&factory.dir)?.display()
    );
    let env: Vec<String> = factory
        .otlp()
        .map(|_| {
            let ids = format!("priory.task.id={},priory.run.id={run}", admission.task);
            match std::env::var("OTEL_RESOURCE_ATTRIBUTES") {
                Ok(own) if !own.is_empty() => format!("OTEL_RESOURCE_ATTRIBUTES={own},{ids}"),
                _ => format!("OTEL_RESOURCE_ATTRIBUTES={ids}"),
            }
        })
        .into_iter()
        .chain(guard_env(factory))
        .chain(crate::todo::connectors_env(db)?)
        .chain(crate::gauge::env(&agent.value))
        .chain(servers_env(&agent.value, &servers))
        .chain(std::iter::once(factory_dir))
        .chain(
            checkout
                .is_some()
                .then(|| "PRIORY_CHECKOUT=detached".to_owned()),
        )
        .chain(
            (staged && step.effect == factory::Effect::Irreversible)
                .then(|| "PRIORY_STAGED=1".to_owned()),
        )
        .collect();
    let mut trust = false;
    let mut direnv = None;
    if factory.trust_worktrees() {
        let grants = match repo.filter(|_| !consulted) {
            None => priory_runtime::trust::grant_consult(
                harness(&agent.value.harness),
                home,
                dir,
                account_dir,
            ),
            Some(repo) if factory.names_repo(repo) => priory_runtime::trust::grant(
                harness(&agent.value.harness),
                home,
                repo,
                dir,
                account_dir,
            ),
            Some(repo) => vec![priory_runtime::trust::Grant {
                path: worktree.clone(),
                file: std::path::PathBuf::new(),
                outcome: priory_runtime::trust::Outcome::Refused,
                why: Some(format!("the factory does not name {repo}")),
            }],
        };
        let tx = db.transaction()?;
        for grant in &grants {
            crate::trace::trusted(&tx, trace, run, agent.value.harness.name(), grant, None)?;
        }
        tx.commit()?;
        trust = grants.iter().any(|grant| {
            use priory_runtime::trust::Outcome;
            matches!(grant.outcome, Outcome::Granted | Outcome::Present)
        });
        // direnv's grant names the task's worktree, so a detached checkout loads no `.envrc`.
        if let Some(repo) = repo.filter(|repo| !consulted && factory.names_repo(repo))
            && checkout.is_none()
        {
            let folder = priory_runtime::trust::direnv_folder(home, &session);
            let base = state::root_base(db, admission.task)?;
            let grants =
                priory_runtime::trust::direnv(home, repo, &worktree, base.as_deref(), &folder);
            let tx = db.transaction()?;
            for grant in &grants {
                crate::trace::trusted(&tx, trace, run, "direnv", grant, None)?;
            }
            if let Some(why) = grants.iter().find_map(|grant| grant.why.as_deref()) {
                state::without_envrc(&tx, admission.task, why)?;
            }
            tx.commit()?;
            if grants
                .iter()
                .any(|grant| grant.outcome == priory_runtime::trust::Outcome::Granted)
            {
                state::direnv(db, run, 1)?;
                direnv = Some(folder);
            }
        }
    }
    let started = Started {
        name,
        tmux: &tmux,
        dir,
        session: &session,
        resume: resume.as_deref(),
        prompt: first.as_deref(),
        debate: turn.is_some(),
        gives_up: factory.give_up_after(trace.machine.as_deref()).is_some(),
        servers: &servers,
        jail: jail.as_ref(),
        trust,
        direnv: direnv.as_deref(),
        secrets: &secrets,
        confined,
        jam: admission.trigger == crate::jam::TRIGGER,
        account: account_dir,
    };
    let launched = launch(factory, &agent.value, &sources, home, scope, &env, &started);
    if launched.is_ok() && step.attach {
        crate::attach::start(db, trace, home, admission.task, run, &tmux, attaching)?;
    }
    Ok(launched)
}

/// The Claude account a run of `agent` starts on, or why it waits: a resumed `session` stays on
/// the account it started on, and a new one takes the first the agent may use with room. None for
/// a Codex run.
fn account(
    db: &Connection,
    factory: &Factory,
    agent: &factory::Loaded<factory::Agent>,
    resumes: bool,
    session: &str,
) -> rusqlite::Result<Result<Option<Chosen>, String>> {
    use crate::plan_usage::pick::{Usage, Wanted};
    if matches!(agent.value.harness, Harness::Codex) {
        return Ok(Ok(None));
    }
    let usage = Usage::of(factory);
    let chosen = match resumes {
        true => usage.choose(Wanted::Session(&state::session_account(db, session)?)),
        false => usage.choose(Wanted::Fresh(&agent.value)),
    };
    Ok(chosen.map(Some))
}

/// The Claude account a cloud run of `agent` starts on, or why it waits: a feedback round that
/// reuses cloud session `reused` stays on that session's account, and a new session takes the
/// first the agent may use with room.
fn cloud_account(
    db: &Connection,
    factory: &Factory,
    agent: &factory::Agent,
    reused: Option<&str>,
) -> rusqlite::Result<Result<Chosen, String>> {
    use crate::plan_usage::pick::{Usage, Wanted};
    let usage = Usage::of(factory);
    Ok(match reused {
        Some(thread) => usage.choose(Wanted::Session(&state::thread_account(db, thread)?)),
        None => usage.choose(Wanted::Fresh(agent)),
    })
}

/// A task's worktree, made or kept, its branch and the branch it stacks on.
struct Worktree {
    path: std::path::PathBuf,
    branch: String,
    base: Option<String>,
}

/// Logs each skill agent `name` names that neither the factory nor the kit holds, once a run of it
/// starts: a start can take several passes.
fn missing_skills(name: &str, sources: &crate::kit::Sources) {
    for skill in &sources.missing {
        let held = match sources.commit {
            Some(commit) => format!(
                "which neither the factory nor kit commit {} holds",
                &commit[..commit.len().min(12)]
            ),
            None => "which the factory does not hold, and this runner has no kit commit yet".into(),
        };
        eprintln!("priory daemon: agent {name} names skill {skill}, {held}");
    }
}

/// The task's worktree, with the recipe's setup done. None while it waits, as while a thread makes
/// it for `agent`'s run. The outer error stops the daemon; the inner one blocks the task.
#[allow(clippy::too_many_arguments)]
fn worktree_of(
    db: &mut Connection,
    trace: &crate::trace::Trace,
    runner: Option<&str>,
    home: &Path,
    admission: &Admission,
    (recipes, making): (&mut crate::recipe::Running, &mut super::making::Making),
    repo: &str,
    agent: &str,
) -> Result<Result<Option<Worktree>, String>, Error> {
    let factory = trace.factory;
    let folder = worktree_name(db, runner, admission.task)?;
    let base = base_branch(db, admission.task)?;
    let found = runtime::worktree_found(home, repo, &folder);
    // Once a thread made the worktree from the other task's branch, that commit is its base: a
    // later move of that branch is ordinary work, as for a task that runs.
    if base.is_some() && !found && parent_moved(db, home, admission.task)? {
        return Ok(Ok(None));
    }
    let failed = making.failure(admission.task).map(Err);
    let made = match failed {
        Some(failed) => failed,
        None if found => runtime::worktree(
            home,
            repo,
            &folder,
            base.as_deref(),
            factory.trust_worktrees(),
            factory.cloud_repo(repo),
        ),
        None => {
            if let Some(reason) = making.waits(home, repo) {
                set_reason(db, admission.task, &reason)?;
                return Ok(Ok(None));
            }
            let plan = super::making::Plan {
                repo,
                folder: &folder,
                from: base.as_deref(),
                vouch: factory.trust_worktrees(),
                keep: factory.cloud_repo(repo),
            };
            making.begin(db, home, admission.task, agent, plan)?;
            return Ok(Ok(None));
        }
    };
    let (worktree, branch) = match made {
        Ok((worktree, branch, added)) => {
            let stacked = (repo, base.is_some());
            let tx = db.transaction()?;
            super::making::found(&tx, trace, admission.task, stacked, &worktree, &added)?;
            tx.commit()?;
            (worktree, branch)
        }
        Err(reason) if runtime::waits(&reason) => {
            set_reason(db, admission.task, &reason)?;
            return Ok(Ok(None));
        }
        Err(reason) => return Ok(Err(reason)),
    };
    match crate::recipe::before_run(db, factory, home, admission.task, recipes)? {
        crate::recipe::Before::Go => {}
        crate::recipe::Before::Waits => return Ok(Ok(None)),
        crate::recipe::Before::Blocked(reason) => return Ok(Err(reason)),
    }
    Ok(Ok(Some(Worktree {
        path: worktree,
        branch,
        base,
    })))
}
