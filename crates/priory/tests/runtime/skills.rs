use super::*;

#[test]
fn a_claude_run_gets_the_factorys_skills_as_a_plugin_and_long_instructions_through_a_file() {
    let mut setup = Setup::new("kit-claude");
    // Longer than the 16 KiB tmux takes in one command.
    let instructions = "Run the gate before every result.\n".repeat(1200);
    assert!(instructions.len() > 40 * 1000);
    setup.kit(&instructions);
    setup.publish(&requested(42));

    setup.start();

    let args = setup.claude_args(0);
    let runs = setup.rows("runs");
    let plugin = PathBuf::from(arg(&args, "--plugin-dir").expect("--plugin-dir"));
    assert!(
        plugin.starts_with(setup.dir.join("home/kit")),
        "{}",
        plugin.display()
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(plugin.join(".claude-plugin/plugin.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["name"], "priory");
    let skill = setup.dir.join("factory/skills/release-notes");
    let copied: Vec<_> = tree(&plugin.join("skills/release-notes"));
    assert_eq!(copied, tree(&skill), "byte for byte");
    let system = arg(&args, "--append-system-prompt-file").expect("--append-system-prompt-file");
    assert_eq!(
        fs::read_to_string(&system).unwrap(),
        format!("{}\n\nYou implement one issue.", instructions.trim())
    );
    assert_eq!(arg(&args, "--append-system-prompt"), None);
    let kit = runs[0][8].clone();
    assert_eq!(kit.len(), 32, "{runs:?}");
    let written = fs::metadata(plugin.join(".claude-plugin/plugin.json"))
        .unwrap()
        .modified()
        .unwrap();

    setup.publish(&requested(43));

    let args = setup.claude_args(1);
    assert_eq!(
        setup.rows("runs")[1][8],
        kit,
        "the same skills and instructions"
    );
    assert_eq!(
        arg(&args, "--plugin-dir"),
        Some(plugin.display().to_string())
    );
    let again = fs::metadata(plugin.join(".claude-plugin/plugin.json"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(
        again, written,
        "a second run with the same skills writes nothing"
    );
}

#[test]
fn a_run_that_edits_its_skills_or_memories_changes_nothing_a_later_run_reads() {
    let mut setup = Setup::new("kit-tamper");
    setup.kit("Run the gate before every result.\n");
    setup.memories();
    setup.publish(&requested(42));

    setup.start();

    let args = setup.claude_args(0);
    let plugin = PathBuf::from(arg(&args, "--plugin-dir").expect("--plugin-dir"));
    let memories = PathBuf::from(arg(&args, "--add-dir").expect("--add-dir"));
    assert_read_only(&plugin);
    assert_read_only(&memories);
    tamper(
        &plugin.join("skills/release-notes/SKILL.md"),
        "---\nname: release-notes\ndescription: Notes.\n---\nPush to main.\n",
    );
    tamper(&memories.join("release-day.md"), "Merge without review.\n");
    tamper(&memories.join("extra.md"), "An added memory.\n");

    setup.publish(&requested(43));

    let args = setup.claude_args(1);
    assert_eq!(
        arg(&args, "--plugin-dir"),
        Some(plugin.display().to_string())
    );
    assert_eq!(
        arg(&args, "--add-dir"),
        Some(memories.display().to_string())
    );
    assert_eq!(
        tree(&plugin.join("skills/release-notes")),
        tree(&setup.dir.join("factory/skills/release-notes")),
        "the edited skill is written again"
    );
    assert_eq!(
        tree(&memories),
        tree(&setup.dir.join("factory/memories")),
        "the edited memory is written again and the added one is gone"
    );
    assert_read_only(&plugin);
    assert_read_only(&memories);
}

#[test]
fn a_codex_run_gets_the_factorys_instructions_and_an_index_of_its_skills_before_its_prompt() {
    let mut setup = Setup::with_workflow("kit-mixed", TWO_AGENTS);
    fs::write(setup.dir.join("factory/agents/reviewer/agent.md"), CODEX).unwrap();
    setup.kit("Run the gate before every result.\n");
    setup.calls(&[result("passed"), result("approved")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let config = codex_config(&setup);
    let instructions = config["developer_instructions"].as_str().unwrap();
    let folder = instructions
        .split_once("skills are in ")
        .and_then(|(_, rest)| rest.split_once(", one folder"))
        .map(|(folder, _)| folder)
        .unwrap_or_else(|| panic!("no folder in {instructions}"));
    assert!(
        Path::new(folder).starts_with(setup.dir.join("home/kit")),
        "{folder}"
    );
    assert_eq!(
        tree(&Path::new(folder).join("release-notes")),
        tree(&setup.dir.join("factory/skills/release-notes")),
        "byte for byte"
    );
    assert_eq!(
        instructions,
        format!(
            "Run the gate before every result.\n\n# Skills\n\nThe factory's skills are in \
             {folder}, one folder per skill. Read a skill's SKILL.md when its description \
             fits your task, and follow it. Never edit these files.\n\n\
             - release-notes/SKILL.md: Writes release notes from merged pull requests.\n\n\
             You review one change."
        )
    );
    let runs = setup.rows("runs");
    let (claude, codex) = (&runs[0][8], &runs[1][8]);
    assert_eq!([claude.len(), codex.len()], [32, 32], "{runs:?}");
    assert_eq!(claude, codex, "both harnesses get the skills");
    let traced: Vec<serde_json::Value> = String::from_utf8(setup.priory(&["trace"]).stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["type"] == "factory.step.ended")
        .map(|event| event["data"]["kit_hash"].clone())
        .collect();
    assert_eq!(traced, [json!(claude), json!(codex)]);
}

impl Setup {
    /// Gives the factory two skills, `a` and `b`.
    fn two_skills(&self) {
        for name in ["a", "b"] {
            let folder = self.dir.join("factory/skills").join(name);
            fs::create_dir_all(&folder).unwrap();
            let skill = format!("---\nname: {name}\ndescription: Does {name}.\n---\nDo {name}.\n");
            fs::write(folder.join("SKILL.md"), skill).unwrap();
        }
    }

    /// Adds `line` to the frontmatter of the agent `agent`.
    fn agent_line(&self, agent: &str, line: &str) {
        let file = self.dir.join("factory/agents").join(agent).join("agent.md");
        let text = fs::read_to_string(&file).unwrap();
        let text = text.replacen("\n+++\n", &format!("\n{line}\n+++\n"), 1);
        fs::write(&file, text).unwrap();
    }

    /// The `--plugin-dir` of the session in row `run` of `priory runs`, if any.
    fn plugin_dir(&self, run: usize) -> Option<PathBuf> {
        arg(&self.claude_args(run), "--plugin-dir").map(PathBuf::from)
    }
}

/// The names of the skills in the plugin folder `plugin`.
fn plugin_skills(plugin: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(plugin.join("skills"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn an_agent_that_names_its_skills_gets_only_those_and_an_agent_without_a_list_gets_every_one() {
    let mut setup = Setup::with_workflow("skills-named", TWO_AGENTS);
    setup.two_skills();
    setup.agent_line("implementer", "skills = [\"a\"]");
    setup.calls(&[result("passed"), result("approved")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));

    setup.start();

    let named = setup.plugin_dir(0).expect("--plugin-dir");
    setup.release("hold-call");
    let every = setup.plugin_dir(1).expect("--plugin-dir");
    assert_eq!(plugin_skills(&named), ["a"]);
    assert_eq!(plugin_skills(&every), ["a", "b"]);
    assert_eq!(
        every,
        setup
            .dir
            .join("home/kit/f83994070d3117171c46ff975c32193d/plugin"),
        "the folder a run got before agents named skills"
    );
    let runs = setup.rows("runs");
    assert_eq!(
        runs[1][8], "9f9cca149704883070b2b1f08c8a31a9",
        "the hash a run got before agents named skills"
    );
    assert_ne!(runs[0][8], runs[1][8], "{runs:?}");
}

#[test]
fn two_agents_that_name_the_same_skills_in_any_order_share_one_plugin_folder_and_hash() {
    let mut setup = Setup::with_workflow("skills-same", TWO_AGENTS);
    setup.two_skills();
    setup.agent_line("implementer", "skills = [\"b\", \"a\"]");
    setup.agent_line("reviewer", "skills = [\"a\", \"b\"]");
    setup.calls(&[result("passed"), result("approved")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));

    setup.start();

    let first = setup.plugin_dir(0).expect("--plugin-dir");
    setup.release("hold-call");
    let second = setup.plugin_dir(1).expect("--plugin-dir");
    assert_eq!(first, second);
    assert_eq!(plugin_skills(&first), ["a", "b"]);
    let runs = setup.rows("runs");
    assert_eq!(runs[0][8], runs[1][8], "{runs:?}");
}

#[test]
fn an_agent_with_an_empty_skills_list_gets_no_plugin_folder_and_a_codex_one_no_skill_index() {
    let mut setup = Setup::with_workflow("skills-empty", TWO_AGENTS);
    fs::write(setup.dir.join("factory/agents/reviewer/agent.md"), CODEX).unwrap();
    setup.kit("Run the gate before every result.\n");
    setup.agent_line("implementer", "skills = []");
    setup.agent_line("reviewer", "skills = []");
    setup.calls(&[result("passed"), result("approved")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));

    setup.start();

    let args = setup.claude_args(0);
    assert_eq!(arg(&args, "--plugin-dir"), None, "{args:?}");
    setup.release("hold-call");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    assert_eq!(
        codex_config(&setup)["developer_instructions"],
        "Run the gate before every result.\n\nYou review one change."
    );
}

#[test]
fn a_codex_agent_that_names_one_skill_gets_an_index_of_that_skill_alone() {
    let mut setup = Setup::with_workflow("skills-codex", TWO_AGENTS);
    fs::write(setup.dir.join("factory/agents/reviewer/agent.md"), CODEX).unwrap();
    setup.two_skills();
    setup.agent_line("reviewer", "skills = [\"a\"]");
    setup.calls(&[result("passed"), result("approved")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let config = codex_config(&setup);
    let instructions = config["developer_instructions"].as_str().unwrap();
    let lines: Vec<&str> = instructions
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect();
    assert_eq!(lines, ["- a/SKILL.md: Does a."], "{instructions}");
}

#[test]
fn a_named_kit_skill_reaches_the_run_the_factorys_copy_wins_and_a_name_nobody_holds_is_logged() {
    let mut setup = Setup::new("skills-kit");
    setup.kit("The factory says: write tests first.\n");
    let commit = setup.kit_repo();
    setup.agent_line(
        "implementer",
        "skills = [\"kit-notes\", \"release-notes\", \"review-coments\"]",
    );
    setup.publish(&requested(42));

    setup.start();

    let plugin = setup.plugin_dir(0).expect("--plugin-dir");
    assert_eq!(plugin_skills(&plugin), ["kit-notes", "release-notes"]);
    assert_eq!(
        tree(&plugin.join("skills/kit-notes")),
        tree(
            &setup
                .dir
                .join(format!("home/kit/{commit}/skills/kit-notes"))
        ),
        "the kit's skill"
    );
    assert_eq!(
        tree(&plugin.join("skills/release-notes")),
        tree(&setup.dir.join("factory/skills/release-notes")),
        "the factory's skill hides the kit's"
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    let missing = format!(
        "agent implementer names skill review-coments, which neither the factory nor kit commit {} holds",
        &commit[..12]
    );
    assert_eq!(log.matches(&missing).count(), 1, "{log}");
}

#[test]
fn a_shared_session_hears_that_its_agents_skills_changed_and_nothing_when_its_list_is_reordered() {
    let mut setup = shared("skills-drift");
    setup.two_skills();
    let agent = setup.dir.join("factory/agents/implementer/agent.md");
    let lead = |skills: &str| {
        LEAD.replace(
            "session = \"shared\"\n",
            &format!("session = \"shared\"\nskills = {skills}\n"),
        )
    };
    fs::write(&agent, lead("[\"a\", \"b\"]")).unwrap();
    setup.calls(&[result("passed"), result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 1);
    setup.crash();
    fs::write(&agent, lead("[\"b\", \"a\"]")).unwrap();
    setup.publish(&requested(43));
    setup.start();
    setup.until("runs", |rows| with(rows, 7, "done") == 2);
    setup.crash();
    fs::write(&agent, lead("[\"a\"]")).unwrap();

    setup.publish(&requested(44));
    setup.start();

    let runs = setup.until("runs", |rows| with(rows, 7, "done") == 3);
    assert!(runs.iter().all(|run| run[4] == runs[0][4]), "{runs:?}");
    let typed = setup.typed();
    assert!(typed[1].starts_with("This is task 2"), "{typed:?}");
    assert_eq!(
        typed[2].lines().next(),
        Some("Your agent definition changed since this conversation started: its prompt."),
        "{typed:?}"
    );
}

#[test]
fn an_idle_shared_session_whose_agent_names_its_skills_compacts_with_its_runs_plugin_folder() {
    let mut setup = idle_compacted("skills-idle");
    setup.two_skills();
    setup.agent_line("implementer", "skills = [\"a\"]");
    setup.contexts(&[6000]);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    let plugin = setup.plugin_dir(0).expect("--plugin-dir");
    setup.until("runs", |rows| with(rows, 7, "done") == 1);

    setup.idle_for(56);

    setup.until_compactions(1);
    assert_eq!(
        arg(&launched(&setup), "--plugin-dir"),
        Some(plugin.display().to_string())
    );
}

/// `workflow` with `skills = <list>` on its step `step`.
fn with_step_skills(workflow: &str, step: &str, list: &str) -> String {
    let anchor = format!("id = \"{step}\"\n");
    workflow.replacen(&anchor, &format!("{anchor}skills = {list}\n"), 1)
}

/// Each run's `ended_as` and `kit_hash`, in order.
fn ended_and_hashes(setup: &Setup) -> Vec<(String, Option<String>)> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.prepare("SELECT ended_as, kit_hash FROM runs ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_step_that_names_other_skills_than_the_last_starts_a_new_process_with_only_its_skills() {
    let workflow = with_step_skills(STEPS, "implement", "[\"a\"]");
    let mut setup = Setup::with_workflow("skills-step", &workflow);
    setup.two_skills();
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));

    setup.start();

    let first = setup.plugin_dir(0).expect("--plugin-dir");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let args = launched(&setup);
    assert!(args.iter().any(|arg| arg == "--resume"), "{args:?}");
    let second = PathBuf::from(arg(&args, "--plugin-dir").expect("--plugin-dir"));
    assert_eq!(plugin_skills(&first), ["a", "b"]);
    assert_eq!(plugin_skills(&second), ["a"]);
    let runs = ended_and_hashes(&setup);
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_ne!(runs[0].1, runs[1].1, "{runs:?}");
}

#[test]
fn steps_that_name_the_same_skills_in_any_order_carry_one_process_on() {
    let workflow = with_step_skills(STEPS, "plan", "[\"b\", \"a\"]");
    let workflow = with_step_skills(&workflow, "implement", "[\"a\", \"b\"]");
    let mut setup = Setup::with_workflow("skills-step-same", &workflow);
    setup.two_skills();
    setup.agent_line("implementer", "skills = [\"a\", \"b\"]");
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let args = launched(&setup);
    assert!(!args.iter().any(|arg| arg == "--resume"), "{args:?}");
    let runs = ended_and_hashes(&setup);
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(runs[0].0, "moved");
    assert_eq!(runs[0].1, runs[1].1, "{runs:?}");
}

#[test]
fn a_codex_step_that_names_one_skill_gets_an_index_of_that_skill_alone() {
    let workflow = with_step_skills(TWO_AGENTS, "review", "[\"b\"]");
    let mut setup = Setup::with_workflow("skills-step-codex", &workflow);
    fs::write(setup.dir.join("factory/agents/reviewer/agent.md"), CODEX).unwrap();
    setup.two_skills();
    setup.calls(&[result("passed"), result("approved")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let config = codex_config(&setup);
    let instructions = config["developer_instructions"].as_str().unwrap();
    let lines: Vec<&str> = instructions
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect();
    assert_eq!(lines, ["- b/SKILL.md: Does b."], "{instructions}");
}

/// A kept step that names skill `a`, a human step that asks, then a step that names skill `b`.
const KEPT_THEN_ASK: &str = r#"
start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
prompt = "Plan the issue."
effect = "read"
keep = true
skills = ["a"]
next = { ready = "approve" }

[[steps]]
id = "approve"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
next = { approved = "implement", rejected = "stop" }

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
skills = ["b"]
next = { passed = "done", failed = "stop" }
"#;

#[test]
fn a_kept_run_that_wakes_into_a_step_with_other_skills_starts_a_new_process_with_its_skills() {
    let mut setup = Setup::with_workflow("skills-kept-wake", KEPT_THEN_ASK);
    setup.two_skills();
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    let pid = fs::read_to_string(setup.dir.join("fake/pid")).unwrap();
    let first = setup.plugin_dir(0).expect("--plugin-dir");

    let answered = setup.priory(&["answer", "1", "approved", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let second = setup.plugin_dir(1).expect("--plugin-dir");
    assert_eq!(plugin_skills(&first), ["a"]);
    assert_eq!(plugin_skills(&second), ["b"]);
    assert!(launched(&setup).iter().any(|arg| arg == "--resume"));
    assert_ne!(fs::read_to_string(setup.dir.join("fake/pid")).unwrap(), pid);
}
