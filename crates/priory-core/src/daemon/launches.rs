use super::*;

/// The most of the diff a detached run's first prompt carries.
const REVIEW_DIFF: usize = 200_000;

/// What a run in a detached checkout of `head` reads after its step's prompt: what it may do there,
/// how to report its checks, the task's goal and testing or its event, and the diff against the
/// task's base.
pub(super) fn review(
    db: &mut Connection,
    task: i64,
    worktree: &Path,
    head: &str,
) -> rusqlite::Result<String> {
    let base: Option<String> =
        db.query_row("SELECT base_sha FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    let range = format!("{}...{head}", base.as_deref().unwrap_or("origin/HEAD"));
    let mut diff = runtime::run(runtime::git(worktree).args(["diff", &range]))
        .unwrap_or_else(|error| format!("Priory could not read the diff: {error}"));
    if diff.len() > REVIEW_DIFF {
        diff.truncate(diff.floor_char_boundary(REVIEW_DIFF));
        diff.push_str(&format!(
            "\n[The diff is cut at {REVIEW_DIFF} bytes. Run `git diff {range}` for the rest.]"
        ));
    }
    let brief = state::brief(db, task)?
        .map(|brief| format!("The task's brief:\n{brief}\n"))
        .unwrap_or_default();
    Ok(format!(
        "You run in your own checkout of commit {head}, detached. Build, run the tests and run your own scripts there. Nothing you change there reaches the task's branch, and Priory denies every push from it.\n\
         Report each check you run in your result's `evidence`: the command, its exit code and the output lines that matter.\n\
         {brief}\
         The change, as `git diff {range}`:\n{diff}"
    ))
}

/// What a shared session starts with: digests of its agent's prompt, tools, model and flags.
pub(super) fn definition(
    factory: &Factory,
    agent: &factory::Agent,
    sources: &crate::kit::Sources,
) -> serde_json::Value {
    let digest = |part: serde_json::Value| {
        Sha256::digest(part.to_string().as_bytes())[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let permissions = &agent.permissions;
    serde_json::json!({
        // Without the factory's skills or instructions, the digest is the one sessions stored before them.
        "prompt": match sources.hash() {
            None => digest(serde_json::json!(factory.prompt(agent))),
            Some(kit) => digest(serde_json::json!([factory.prompt(agent), kit])),
        },
        // Without connectors, the digest is the one sessions stored before them.
        "tools": if agent.connectors.is_empty() {
            digest(serde_json::json!([
                agent.mcp_servers,
                permissions.allow,
                permissions.deny,
                agent.connector_sign_in
            ]))
        } else {
            digest(serde_json::json!([
                agent.mcp_servers,
                permissions.allow,
                permissions.deny,
                agent.connector_sign_in,
                agent.connectors
            ]))
        },
        "model": digest(serde_json::json!([agent.model, agent.effort])),
        "flags": digest(serde_json::json!(permissions.default_mode.map(PermissionMode::as_str))),
    })
}

/// The line that tells a resumed session which parts of its agent changed since `stored`, if any.
pub(super) fn changed(stored: &str, definition: &serde_json::Value) -> Option<String> {
    let stored: serde_json::Value = serde_json::from_str(stored).ok()?;
    let parts: Vec<&str> = ["prompt", "tools", "model", "flags"]
        .into_iter()
        .filter(|part| stored[part] != definition[part])
        .collect();
    (!parts.is_empty()).then(|| {
        format!(
            "Your agent definition changed since this conversation started: its {}.",
            parts.join(", ")
        )
    })
}

/// Where and as what a harness starts.
pub(super) struct Started<'a> {
    /// The agent's name.
    pub(super) name: &'a str,
    pub(super) tmux: &'a str,
    pub(super) dir: &'a Path,
    pub(super) session: &'a str,
    pub(super) resume: Option<&'a str>,
    pub(super) prompt: Option<&'a str>,
    pub(super) debate: bool,
    pub(super) gives_up: bool,
    pub(super) servers: &'a priory_runtime::servers::Servers,
    /// The sandbox its harness starts in, if its workflow turns one on.
    pub(super) jail: Option<&'a priory_runtime::jail::Jail>,
    /// Priory recorded the harness's trust in the run's folders, so a Codex run takes its profile.
    pub(super) trust: bool,
    /// The direnv config folder that trusts the run's folders, so the harness starts in `.envrc`.
    pub(super) direnv: Option<&'a Path>,
    /// The daemon's variables the run loses, and the secrets it gets.
    pub(super) secrets: &'a crate::secrets::Resolved,
    /// It starts from the short list, as a staged irreversible run of a factory with `[staged]`.
    pub(super) confined: bool,
    /// It is a jam agent's run, which gets the jam tools.
    pub(super) jam: bool,
    /// The config folder of the Claude account it runs on, when it is not the daemon's own.
    pub(super) account: Option<&'a Path>,
}

/// The MCP servers `agent` names, found in the person's own config of its harness when its run
/// starts in `dir`, so their tokens never enter the factory or the trace.
pub(super) fn servers(
    name: &str,
    agent: &factory::Agent,
    dir: &Path,
) -> Result<priory_runtime::servers::Servers, String> {
    match agent.harness {
        Harness::ClaudeCode | Harness::ClaudeCloud => {
            priory_runtime::servers::claude(&agent.mcp_servers, &agent.connectors, dir)
        }
        Harness::Codex => priory_runtime::servers::codex(&agent.mcp_servers, dir),
    }
    .inspect(|servers| {
        for warning in &servers.warnings {
            eprintln!("priory daemon: agent {name}: {warning}");
        }
    })
    .map_err(|reason| format!("agent {name} {reason}"))
}

/// `PRIORY_MCP_SERVERS` for a run with claude.ai connectors or a server Claude Code provides: the
/// servers its tool guard lets through, as their tools name them. Such a run loads every server
/// and connector of the person's, and the guard denies a tool of any other.
pub(super) fn servers_env(
    agent: &factory::Agent,
    servers: &priory_runtime::servers::Servers,
) -> Option<String> {
    use priory_runtime::servers::tool_server;
    servers.open().then(|| {
        let names: Vec<String> = std::iter::once("priory")
            .chain(agent.mcp_servers.iter().map(String::as_str))
            .chain(servers.connectors.iter().map(String::as_str))
            .map(tool_server)
            .collect();
        format!("PRIORY_MCP_SERVERS={}", names.join(","))
    })
}

/// Starts `agent`'s harness with the flags every run of it gets, so a resumed session keeps them.
pub(super) fn launch(
    factory: &Factory,
    agent: &factory::Agent,
    sources: &crate::kit::Sources,
    home: &Path,
    scope: &[String],
    env: &[String],
    started: &Started,
) -> Result<(), String> {
    let permissions = serde_json::to_value(&agent.permissions).expect("permissions serialize");
    let plugin = sources.plugin(home)?;
    let memories = sources.memories(home)?;
    let mut instructions = sources.run_instructions(
        &memories
            .as_deref()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default(),
    );
    if let (Harness::Codex, Some(plugin)) = (&agent.harness, &plugin) {
        let index = sources.skill_index(&plugin.join("skills").display().to_string());
        instructions = factory::join_instructions(&instructions, &index);
    }
    instructions = factory::join_instructions(&instructions, &factory.consult_index(started.name));
    let tools = if agent.investigator {
        priory_runtime::mcp::Tools::Investigator
    } else if started.jam {
        priory_runtime::mcp::Tools::Jam
    } else if factory.consultable(started.name).is_empty() {
        priory_runtime::mcp::Tools::Worker
    } else {
        priory_runtime::mcp::Tools::Asker
    };
    let mut env = env.to_vec();
    if started.confined {
        env.extend(priory_runtime::runtime::confined_env(home, started.session));
    }
    if let Some(scoped) = sources.scoped(home, plugin.as_deref(), memories.as_deref())? {
        env.push(format!("PRIORY_PATHS={}", scoped.display()));
        env.push(format!("PRIORY_WORKTREE={}", started.dir.display()));
    }
    runtime::launch(
        harness(&agent.harness),
        &Launch {
            tmux: started.tmux,
            dir: started.dir,
            home,
            session: started.session,
            resume: started.resume,
            model: agent.model.as_deref(),
            effort: agent.effort.as_deref(),
            body: &factory.prompt(agent),
            instructions: &instructions,
            plugin: plugin.as_deref(),
            memories: memories.as_deref(),
            prompt: started.prompt,
            permissions,
            permission_mode: agent
                .permissions
                .default_mode
                .map_or("manual", PermissionMode::as_str),
            scope,
            env: &env,
            unset: &started.secrets.unset,
            hidden: &factory.own_secret_envs(),
            secrets: &started.secrets.given,
            debate: started.debate,
            gives_up: started.gives_up,
            servers: started.servers,
            tools,
            jail: started.jail,
            trust: started.trust,
            direnv: started.direnv,
            confined: started.confined,
            account: started.account,
        },
    )
    .map_err(|failed| {
        // The full command runs to kilobytes, so it goes to the daemon's log, not the reason.
        if let Some(command) = &failed.command {
            eprintln!(
                "priory daemon: starting {}: {}\n  command: {command}",
                started.tmux, failed.reason
            );
        }
        failed.reason
    })
}

/// Compacts each shared session left idle past its agent's `idleCompactAt` before its prompt cache
/// expires: it resumes the session in tmux, types `/compact` once Claude started, and kills the
/// session once Claude compacted it.
pub(super) fn compact_idle(
    db: &Connection,
    trace: &Trace,
    home: &Path,
    scope: &[String],
    kit: crate::kit::Current<'_>,
) -> Result<(), Error> {
    let candidates = crate::memories::layer(db, None)?;
    for live in idle::live(db)? {
        let ended_as = match (live.overdue, live.late) {
            (true, _) => Some("timeout"),
            (false, true) => Some("late"),
            _ => None,
        };
        if let Some(ended_as) = ended_as {
            runtime::kill(&live.tmux);
            idle::end(db, live.id, ended_as)?;
            continue;
        }
        if !live.ready {
            continue;
        }
        let typed = match runtime::pane(&live.tmux, &live.session) {
            runtime::Found::Live(pane) => runtime::type_text(&pane, "/compact"),
            runtime::Found::Gone => Err("its pane is gone".to_owned()),
            // Its deadline ends it if tmux never answers.
            runtime::Found::Unknown(_) => continue,
        };
        if let Err(error) = typed {
            eprintln!("priory daemon: compacting {}: {error}", live.tmux);
            runtime::kill(&live.tmux);
            idle::end(db, live.id, "failed")?;
            continue;
        }
        idle::typed(db, live.id)?;
    }
    // A tick that got no answer from tmux starts no compaction, as it starts no run.
    if runtime::unanswered() || runtime::stopping() {
        return Ok(());
    }
    for (name, agent) in &trace.factory.agents {
        let Some(limit) = agent.value.idle_compact_at else {
            continue;
        };
        let Some(due) = idle::due(db, name)? else {
            continue;
        };
        let named = agent.value.skills.as_deref();
        let sources = crate::kit::sources(trace.factory, kit, &candidates, named);
        let tmux = format!("priory-idle-{name}");
        let id = idle::begin(db, name, &due.session, &tmux)?;
        let dir = Path::new(&due.worktree);
        let context = (trace.usage)(Path::new(&due.transcript), 0).and_then(|usage| usage.context);
        // A resume with other flags than the cached conversation's would read it at full price.
        let stored = state::definition(db, &due.session)?;
        let skipped = if !dir.is_dir() {
            Some("no worktree")
        } else if context.is_none_or(|context| context < limit.get()) {
            Some("small")
        } else if stored.is_some_and(|stored| {
            changed(&stored, &definition(trace.factory, &agent.value, &sources)).is_some()
        }) {
            Some("changed")
        } else {
            None
        };
        if let Some(skipped) = skipped {
            idle::end(db, id, skipped)?;
            continue;
        }
        let servers = match servers(name, &agent.value, dir) {
            Ok(servers) => servers,
            Err(error) => {
                eprintln!("priory daemon: compacting {tmux}: {error}");
                idle::end(db, id, "failed")?;
                continue;
            }
        };
        // A compaction resumes the session on its own account, and never on another.
        let account = crate::plan_usage::pick::Usage::of(trace.factory)
            .session_folder(&state::session_account(db, &due.session)?);
        let account = match account {
            Ok(account) => account,
            Err(error) => {
                eprintln!("priory daemon: compacting {tmux}: {error}");
                idle::end(db, id, "failed")?;
                continue;
            }
        };
        // A compaction does no work of a task, so it gets no secret, and loses the daemon's.
        let secrets = crate::secrets::Resolved {
            unset: trace
                .factory
                .scrub(agent.value.secrets.as_deref(), None)
                .unset,
            given: Vec::new(),
        };
        let started = Started {
            name,
            tmux: &tmux,
            dir,
            session: &due.session,
            resume: Some(&due.session),
            prompt: None,
            debate: false,
            gives_up: trace
                .factory
                .give_up_after(trace.machine.as_deref())
                .is_some(),
            servers: &servers,
            jail: None,
            trust: false,
            direnv: None,
            secrets: &secrets,
            confined: false,
            jam: false,
            account: account.as_deref(),
        };
        let env: Vec<String> = guard_env(trace.factory)
            .chain(servers_env(&agent.value, &servers))
            .collect();
        if let Err(error) = launch(
            trace.factory,
            &agent.value,
            &sources,
            home,
            scope,
            &env,
            &started,
        ) {
            eprintln!("priory daemon: compacting {tmux}: {error}");
            idle::end(db, id, "failed")?;
        }
    }
    Ok(())
}

/// `PRIORY_GUARD`: the factory's own guards, which the run's tool guard hook adds to the built-in
/// ones. `PRIORY_PRIVATE`: the factory has private terms, which the hook asks the daemon for.
pub(super) fn guard_env(factory: &Factory) -> impl Iterator<Item = String> {
    let guards = factory.guards();
    let guards = (guards != Default::default()).then(|| {
        let json = serde_json::to_string(&guards).expect("guards serialize");
        format!("PRIORY_GUARD={json}")
    });
    let private = factory.private().map(|_| "PRIORY_PRIVATE=1".to_owned());
    guards.into_iter().chain(private)
}

/// The repository a task works in: its own, else its trigger's for a task stored before tasks
/// had one; a sweeper's and a jam agent's is the `[sweep]` repository.
pub(crate) fn repo_of<'f>(
    factory: &'f Factory,
    trigger: &str,
    repo: Option<&'f str>,
) -> Option<&'f str> {
    if trigger == stall::TRIGGER || trigger == crate::jam::TRIGGER {
        return Some(factory.sweep().repo());
    }
    repo.or_else(|| factory.triggers.get(trigger)?.value.repo.as_deref())
}

/// The harness that runs `agent`; Claude Code for an agent the factory lost.
pub(super) fn harness_of(factory: &Factory, agent: &str) -> &'static dyn runtime::Harness {
    factory
        .agents
        .get(agent)
        .map_or(&runtime::ClaudeCode, |agent| harness(&agent.value.harness))
}

pub(super) fn harness(harness: &Harness) -> &'static dyn runtime::Harness {
    match harness {
        Harness::ClaudeCode | Harness::ClaudeCloud => &runtime::ClaudeCode,
        Harness::Codex => &runtime::Codex,
    }
}
