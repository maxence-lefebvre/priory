use super::*;

#[test]
fn a_remembered_fact_reaches_its_own_tasks_next_run_at_once_and_other_tasks_once_a_person_accepts_it()
 {
    let mut a = runner("remember", "a", None);
    let mut b = runner("remember", "b", Some(&a));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    b.calls(&[
        ask(),
        json!([
            remember("release-day", "Releases go out on Wednesdays."),
            ask()
        ]),
    ]);
    a.calls(&[json!([
        remember("release-day", "Releases go out on Tuesdays."),
        ask()
    ])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let (text, failed) = reply(&a.replies()[0]);
    assert!(!failed, "{text}");
    logged(
        &a,
        "priory.memory.written",
        json!({ "name": "release-day", "runner": "a", "task": "github:owner/repo#1" }),
    );

    let resumed = a.answer_and_relaunch(1);
    assert_eq!(
        remembered(&resumed),
        [(
            "release-day.md".to_owned(),
            "Releases go out on Tuesdays.".to_owned()
        )],
        "the task that wrote it gets it at once"
    );
    let (text, failed) = a.recall(1, "release-day");
    assert!(
        !failed && text.contains("Releases go out on Tuesdays."),
        "{text}"
    );
    a.crash();

    b.publish(&requested(2));
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    let candidates = b.until_candidates(|candidates| candidates.len() == 1);
    let first = candidate(
        &candidates,
        "release-day",
        Some("Releases go out on Tuesdays."),
    );
    assert_eq!(candidates[0]["state"], "pending");
    assert_eq!(
        remembered(&b.claude_args(0)),
        [],
        "another task waits for a person"
    );
    let (text, failed) = b.recall(0, "release-day");
    assert!(failed, "{text}");
    let desk = b.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    let items: Vec<&serde_json::Value> = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "memories")
        .collect();
    assert_eq!(items.len(), 1, "{desk}");
    assert_eq!(items[0]["candidates"][0]["id"], json!(first));

    b.decide("accept", &first);
    b.publish(&requested(3));
    b.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    assert_eq!(
        remembered(&b.claude_args(1)),
        [(
            "release-day.md".to_owned(),
            "Releases go out on Tuesdays.".to_owned()
        )],
        "an accepted candidate reaches every task"
    );
    b.until_candidates(|candidates| {
        candidates.len() == 2
            && candidates
                .iter()
                .all(|candidate| candidate["state"] != "sending")
    });
    let desk = b.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    assert_eq!(
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "memories")
            .map(|item| item["candidates"].as_array().unwrap().len())
            .collect::<Vec<_>>(),
        [1],
        "only the overwrite waits: {desk}"
    );
    b.crash();

    a.publish(&requested(4));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let candidates = a.until_candidates(|candidates| {
        candidates.len() == 2
            && candidates
                .iter()
                .any(|candidate| candidate["state"] == "accepted")
    });
    let second = candidate(
        &candidates,
        "release-day",
        Some("Releases go out on Wednesdays."),
    );
    assert_eq!(
        remembered(&a.claude_args(2)),
        [(
            "release-day.md".to_owned(),
            "Releases go out on Tuesdays.".to_owned()
        )],
        "accepting a candidate never accepts a later write of its name"
    );

    a.decide("accept", &second);
    a.publish(&requested(5));
    assert_eq!(
        remembered(&a.claude_args(3)),
        [(
            "release-day.md".to_owned(),
            "Releases go out on Wednesdays.".to_owned()
        )],
        "the later accept wins"
    );
}

#[test]
fn a_forget_of_a_kit_memory_hides_it_from_its_own_task_at_once_and_from_every_runner_once_accepted()
{
    let mut a = runner("forget-kit", "a", None);
    let mut b = runner("forget-kit", "b", Some(&a));
    a.kit_repo();
    b.kit_repo();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[json!([forget("kit-fact"), ask()])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let first = a.claude_args(0);
    assert_eq!(
        remembered(&first),
        [("kit-fact.md".to_owned(), "The kit lives in git.".to_owned())]
    );
    a.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    assert_eq!(
        remembered(&a.answer_and_relaunch(1)),
        [],
        "the task that forgot it no longer gets it"
    );
    a.crash();

    b.publish(&requested(2));
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    let candidates = b.until_candidates(|candidates| candidates.len() == 1);
    assert_eq!(candidates[0]["forget"], true, "{candidates:?}");
    assert_eq!(
        remembered(&b.claude_args(0)),
        [("kit-fact.md".to_owned(), "The kit lives in git.".to_owned())],
        "a forget waits for a person too"
    );

    let tombstone = candidate(&candidates, "kit-fact", None);
    b.decide("accept", &tombstone);
    b.publish(&requested(3));
    assert_eq!(remembered(&b.claude_args(1)), []);
    b.crash();

    a.publish(&requested(4));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until_candidates(|candidates| candidates[0]["state"] == "accepted");
    assert_eq!(
        remembered(&a.claude_args(2)),
        [],
        "every runner reads the accept"
    );
}

#[test]
fn a_person_retires_an_accepted_memory_and_later_runs_get_the_kits_again() {
    let mut a = runner("retire", "a", None);
    a.kit_repo();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[json!([
        remember("kit-fact", "The kit moved to Mercurial."),
        ask()
    ])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let candidates = a.until_candidates(|candidates| {
        candidates.len() == 1 && candidates[0]["state"] == "pending"
    });
    let id = candidate(&candidates, "kit-fact", Some("The kit moved to Mercurial."));
    a.decide("accept", &id);
    a.publish(&requested(2));
    assert_eq!(
        remembered(&a.claude_args(1)),
        [(
            "kit-fact.md".to_owned(),
            "The kit moved to Mercurial.".to_owned()
        )]
    );

    let factory = a.dir.join("factory");
    let retired = a.priory(&["memories", "drop", factory.to_str().unwrap(), &id]);
    assert!(retired.status.success(), "{retired:?}");
    assert_eq!(
        String::from_utf8_lossy(&retired.stdout),
        "kit-fact retired: every runner applies it as it reads the log\n"
    );
    a.until_candidates(|candidates| candidates[0]["state"] == "retired");
    a.publish(&requested(3));

    assert_eq!(
        remembered(&a.claude_args(2)),
        [("kit-fact.md".to_owned(), "The kit lives in git.".to_owned())],
        "the retired candidate no longer overrides the kit"
    );
    let again = a.priory(&["memories", "drop", factory.to_str().unwrap(), &id]);
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        format!("priory memories: candidate {id} is retired\n")
    );
}

#[test]
fn remember_refuses_a_bad_name_a_long_text_and_a_credential_and_a_dropped_candidate_takes_no_accept()
 {
    let mut setup = Setup::with_workflow("remember-refused", STEPS);
    setup.publish(&requested(42));
    setup.start();
    let session = setup.until("runs", |rows| rows.len() == 1)[0][4].clone();
    let calls = [
        remember("Release_Day", "Tuesdays."),
        remember("release-day", &"x".repeat(4096)),
        remember("token", "Use ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123 to push."),
        remember("release-day", "Releases go out on Tuesdays."),
    ];
    let replies: Vec<(String, bool)> = calls
        .into_iter()
        .map(|call| reply(&setup.mcp(&session, &[mcp_call(call)])[0]))
        .collect();

    assert_eq!(
        replies[..3]
            .iter()
            .map(|(text, failed)| (text.as_str(), *failed))
            .collect::<Vec<_>>(),
        [
            (
                "a memory's name has lowercase letters, digits and hyphens, and starts with a letter or a digit",
                true
            ),
            (
                "a memory holds one fact in at most 4096 bytes: this one is 4161 bytes",
                true
            ),
            (
                "the text looks like it holds a credential: a memory reaches every later run, so keep secrets out of it",
                true
            ),
        ]
    );
    assert!(!replies[3].1, "{:?}", replies[3]);
    let candidates = setup.until_candidates(|candidates| {
        candidates.len() == 1 && candidates[0]["state"] == "pending"
    });
    let id = candidates[0]["id"].as_str().unwrap().to_owned();
    let listed = setup.rows("memories");
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(
        listed[0][..4],
        [id.as_str(), "release-day", "remember", "pending"]
    );

    setup.decide("drop", &id);
    let factory = setup.dir.join("factory");
    let accepted = setup.priory(&["memories", "accept", factory.to_str().unwrap(), &id]);
    assert!(!accepted.status.success());
    assert_eq!(
        String::from_utf8_lossy(&accepted.stderr).trim(),
        format!("priory memories: candidate {id} is dropped")
    );
    assert!(
        setup.rows("memories").is_empty(),
        "the list shows pending ones"
    );
    let desk = setup.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    assert!(
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] != "memories"),
        "{desk}"
    );
}

const MEMORIES_PR: &str = r#"
start = "open"

[[steps]]
id = "open"
decides = "code"
action = "open-memories-pr"
effect = "irreversible"
autonomous = "a person reviews the pull request before any memory merges"
next = { opened = "done", unchanged = "done", failed = "stop" }
"#;

const KIT_MEMORIES: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "06:00"
key = "kit-memories"
workflow = "memories"
"#;

/// A firing of the daily `kit-memories` schedule, at `scheduled`.
pub(crate) fn memories_day(scheduled: &str) -> Message {
    let key = "schedule:kit-memories";
    Message::new(
        "factory.task.requested",
        json!({
            "workflow": "memories",
            "key": key,
            "band": null,
            "lane": null,
            "trigger": "kit-memories",
            "source": format!("source-{scheduled}"),
            "scheduled": scheduled,
            "prompt": null
        }),
    )
    .subject(key)
}

impl Setup {
    /// Adds the `memories` workflow and the daily schedule that starts it.
    pub(crate) fn memories_pr(&self) {
        for (path, content) in [
            ("factory/workflows/memories.toml", MEMORIES_PR),
            ("factory/triggers/kit-memories.toml", KIT_MEMORIES),
        ] {
            fs::write(self.dir.join(path), content).unwrap();
        }
    }

    /// Runs git in the kit's bare repository and returns its stdout, or none when it fails.
    fn kit_git(&self, args: &[&str]) -> Option<String> {
        let output = git(&self.dir.join("kit.git")).args(args).output().unwrap();
        output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).unwrap())
    }

    /// Waits until this runner recorded `count` actions that ended, and returns them.
    pub(crate) fn until_actions(&self, count: usize) -> Vec<Vec<String>> {
        self.until("actions", |rows| {
            rows.len() == count && rows.iter().all(|row| row[4] != "running")
        })
    }
}

#[test]
fn the_daily_pull_request_carries_each_accepted_memory_as_a_file_in_the_kit_and_never_a_pending_one()
 {
    let mut a = runner("memories-pr", "a", None);
    let mut b = runner("memories-pr", "b", Some(&a));
    a.kit_repo();
    let main = b.kit_repo();
    a.memories_pr();
    b.memories_pr();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[json!([
        remember("release-day", "Releases go out on Tuesdays."),
        forget("kit-fact"),
        remember("gate-cost", "The gate takes ten minutes."),
        ask()
    ])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    a.until_written(3);
    a.crash();

    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    let candidates = b.until_candidates(|candidates| {
        candidates.len() == 3
            && candidates
                .iter()
                .all(|candidate| candidate["state"] == "pending")
    });
    b.decide(
        "accept",
        &candidate(
            &candidates,
            "release-day",
            Some("Releases go out on Tuesdays."),
        ),
    );
    b.decide("accept", &candidate(&candidates, "kit-fact", None));
    b.publish(&memories_day("2026-11-22T06:00:00Z"));

    let actions = b.until_actions(1);
    assert_eq!(
        actions[0][2..5],
        ["open", "open-memories-pr", "opened"],
        "{actions:?}"
    );
    let pushed = b
        .kit_git(&["rev-parse", "priory/memories"])
        .expect("the branch is pushed");
    let pushed = pushed.trim();
    assert_eq!(
        actions[0][6], pushed,
        "the action records the pushed commit"
    );
    assert_eq!(actions[0][5], "-", "the task owns no pull request");
    assert_eq!(
        b.kit_git(&["rev-parse", "priory/memories^"])
            .unwrap()
            .trim(),
        main,
        "the commit sits on the kit's ref"
    );
    assert_eq!(
        b.kit_git(&["show", "priory/memories:memories/release-day.md"])
            .unwrap(),
        "---\nname: release-day\ndescription: \"What release-day says.\"\n---\nReleases go out on Tuesdays.\n",
        "an accepted memory is its file, as runs get it"
    );
    assert_eq!(
        b.kit_git(&["show", "priory/memories:memories/kit-fact.md"]),
        None,
        "an accepted forget removes the file"
    );
    assert_eq!(
        b.kit_git(&["show", "priory/memories:memories/gate-cost.md"]),
        None,
        "a pending candidate stays out"
    );
    assert_eq!(
        b.kit_git(&["diff", "--name-status", "main", "priory/memories"])
            .unwrap(),
        "D\tmemories/kit-fact.md\nA\tmemories/release-day.md\n"
    );
    let gh = b.gh();
    assert_eq!(gh.len(), 2, "{gh:?}");
    assert_eq!(
        gh[0],
        [
            "pr",
            "list",
            "-R",
            "owner/repo",
            "--head",
            "priory/memories",
            "--state",
            "open",
            "--json",
            "number"
        ]
    );
    assert_eq!(
        gh[1][..8],
        [
            "pr",
            "create",
            "-R",
            "owner/repo",
            "--base",
            "main",
            "--head",
            "priory/memories"
        ]
    );
    let body = &gh[1][gh[1].iter().position(|arg| arg == "--body").unwrap() + 1];
    assert!(
        body.contains("`release-day`") && body.contains("`kit-fact`"),
        "{body}"
    );
    assert!(!body.contains("gate-cost"), "{body}");
    assert_eq!(b.rows("tasks")[0][4], "done");

    fs::write(b.dir.join("fake/open-pr"), "7").unwrap();
    b.publish(&memories_day("2026-11-23T06:00:00Z"));

    let actions = b.until_actions(2);
    assert_eq!(actions[1][4], "opened", "{actions:?}");
    assert_eq!(
        actions[1][6], pushed,
        "the same memories on the same ref make the same commit"
    );
    let gh = b.gh();
    assert_eq!(gh.len(), 4, "{gh:?}");
    assert_eq!(gh[3][..5], ["pr", "edit", "7", "-R", "owner/repo"]);

    assert!(
        git(&b.dir.join("kit.git"))
            .args(["update-ref", "refs/heads/main", pushed])
            .status()
            .unwrap()
            .success()
    );
    b.publish(&memories_day("2026-11-24T06:00:00Z"));

    let actions = b.until_actions(3);
    assert_eq!(
        actions[2][4], "unchanged",
        "once the kit holds them, there is nothing to propose: {actions:?}"
    );
    assert_eq!(b.gh().len(), 4, "no pull request call");
    assert_eq!(
        b.kit_git(&["rev-parse", "priory/memories"]).unwrap().trim(),
        pushed
    );
}

#[test]
fn a_run_gets_the_memories_repositorys_memories_after_the_kits_and_before_the_factorys() {
    let mut setup = Setup::new("scriptorium-layers");
    setup.memories();
    let kit_only = setup.dir.join("kit-work/memories/kit-only.md");
    fs::create_dir_all(kit_only.parent().unwrap()).unwrap();
    fs::write(
        &kit_only,
        "---\nname: kit-only\ndescription: Only the kit knows.\n---\nThe kit still counts.\n",
    )
    .unwrap();
    let kit = setup.kit_repo();
    let scriptorium = setup.memories_repo();
    setup.publish(&requested(42));

    setup.start();

    let args = setup.claude_args(0);
    assert_eq!(
        remembered(&args),
        [
            ("gate-cost.md", GATE_COST.trim()),
            ("kit-fact.md", "The scriptorium says otherwise."),
            ("kit-only.md", "The kit still counts."),
            ("release-day.md", "Releases go out on Tuesdays."),
            ("scriptorium-fact.md", "Memories live apart from skills."),
        ]
        .map(|(name, text)| (name.to_owned(), text.to_owned())),
        "the kit's, then the memories repository's, then the factory's"
    );
    assert!(
        setup
            .dir
            .join(format!("home/kit/{scriptorium}-memories/memories"))
            .is_dir(),
        "the memories repository's commit is checked out"
    );
    assert_read_only(&setup.dir.join(format!("home/kit/{scriptorium}-memories")));
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][9], &runs[0][10]], [&kit, &scriptorium]);
}

#[test]
fn a_memory_md_index_in_the_kit_or_the_memories_repository_is_skipped_not_refused() {
    let mut setup = Setup::new("scriptorium-index");
    let index = "# Memory index\n\n- [kit-fact](kit-fact.md): What the kit knows.\n";
    let kit_index = setup.dir.join("kit-work/memories/MEMORY.md");
    fs::create_dir_all(kit_index.parent().unwrap()).unwrap();
    fs::write(&kit_index, index).unwrap();
    let kit = setup.kit_repo();
    let scriptorium_index = setup.dir.join("scriptorium-work/memories/MEMORY.md");
    fs::create_dir_all(scriptorium_index.parent().unwrap()).unwrap();
    fs::write(&scriptorium_index, index).unwrap();
    let scriptorium = setup.memories_repo();
    setup.publish(&requested(42));

    setup.start();

    let args = setup.claude_args(0);
    let names: Vec<String> = remembered(&args)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        names,
        ["gate-cost.md", "kit-fact.md", "scriptorium-fact.md"],
        "MEMORY.md is an index, never a memory"
    );
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][9], &runs[0][10]], [&kit, &scriptorium]);
    assert_eq!(setup.until_memories_banner(|_| true), None);
    assert_eq!(setup.kit_banner(), None);
}

#[test]
fn a_failed_memories_fetch_keeps_the_last_good_commit_and_says_so_on_the_desk() {
    let mut setup = Setup::new("scriptorium-offline");
    let good = setup.memories_repo();
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[10] == good)
    });
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.crash();
    let bare = setup.dir.join("scriptorium.git");
    let gone = setup.dir.join("scriptorium-gone.git");
    fs::rename(&bare, &gone).unwrap();

    setup.start();

    let banner = setup
        .until_memories_banner(|banner| banner.is_some())
        .unwrap_or_default();
    assert!(
        banner.starts_with("the memories repository fails to fetch since ")
            && banner.ends_with(&format!("; runs keep commit {}", &good[..12])),
        "{banner}"
    );
    setup.publish(&requested(43));
    let args = setup.claude_args(1);
    assert_eq!(setup.rows("runs")[1][10], good);
    assert!(
        remembered(&args)
            .iter()
            .any(|(name, _)| name == "scriptorium-fact.md"),
        "{args:?}"
    );

    fs::rename(&gone, &bare).unwrap();
    setup.until_memories_banner(|banner| banner.is_none());
}

#[test]
fn the_daily_pull_request_goes_to_the_memories_repository_when_the_factory_names_one() {
    let mut a = runner("scriptorium-pr", "a", None);
    let mut b = runner("scriptorium-pr", "b", Some(&a));
    a.kit_repo();
    b.kit_repo();
    a.memories_repo();
    let main = b.memories_repo();
    a.memories_pr();
    b.memories_pr();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[json!([
        remember("release-day", "Releases go out on Tuesdays."),
        forget("scriptorium-fact"),
        ask()
    ])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    a.until_written(2);
    a.crash();

    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    let candidates = b.until_candidates(|candidates| {
        candidates.len() == 2
            && candidates
                .iter()
                .all(|candidate| candidate["state"] == "pending")
    });
    b.decide(
        "accept",
        &candidate(
            &candidates,
            "release-day",
            Some("Releases go out on Tuesdays."),
        ),
    );
    b.decide("accept", &candidate(&candidates, "scriptorium-fact", None));
    b.publish(&memories_day("2026-11-22T06:00:00Z"));

    let actions = b.until_actions(1);
    assert_eq!(
        actions[0][2..5],
        ["open", "open-memories-pr", "opened"],
        "{actions:?}"
    );
    assert_eq!(
        b.scriptorium_git(&["rev-parse", "priory/memories^"])
            .expect("the branch is pushed to the memories repository")
            .trim(),
        main,
        "the commit sits on the memories repository's ref"
    );
    assert_eq!(
        b.scriptorium_git(&["diff", "--name-status", "main", "priory/memories"])
            .unwrap(),
        "A\tmemories/release-day.md\nD\tmemories/scriptorium-fact.md\n"
    );
    assert_eq!(
        b.kit_git(&["rev-parse", "--verify", "-q", "priory/memories"]),
        None,
        "the kit gets no branch"
    );
    let gh = b.gh();
    assert_eq!(gh.len(), 2, "{gh:?}");
    assert_eq!(
        gh[1][..8],
        [
            "pr",
            "create",
            "-R",
            "owner/repo",
            "--base",
            "main",
            "--head",
            "priory/memories"
        ]
    );
    let body = &gh[1][gh[1].iter().position(|arg| arg == "--body").unwrap() + 1];
    assert!(body.contains("memories repository"), "{body}");
}

#[test]
fn once_the_kit_held_an_accepted_memory_a_later_edit_in_the_kit_reaches_runs_and_no_pull_request_undoes_it()
 {
    let mut a = runner("takeover", "a", None);
    a.kit_repo();
    a.memories_pr();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[json!([
        remember("kit-fact", "The kit moved to Mercurial."),
        ask()
    ])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let candidates = a.until_candidates(|candidates| {
        candidates.len() == 1 && candidates[0]["state"] == "pending"
    });
    let id = candidate(&candidates, "kit-fact", Some("The kit moved to Mercurial."));
    a.decide("accept", &id);
    a.publish(&memories_day("2026-11-22T06:00:00Z"));
    assert_eq!(a.until_actions(1)[0][4], "opened");

    let work = a.dir.join("kit-work");
    let bare = a.dir.join("kit.git");
    for args in [
        &["fetch", "-q", bare.to_str().unwrap(), "priory/memories"][..],
        &["reset", "-q", "--hard", "FETCH_HEAD"],
    ] {
        assert!(git(&work).args(args).status().unwrap().success());
    }
    fs::write(
        work.join("memories/kit-fact.md"),
        "---\nname: kit-fact\ndescription: What the kit knows.\n---\nThe kit moved back to git.\n",
    )
    .unwrap();
    let edited = a.kit_commit("a person edits the merged memory");
    assert!(
        git(&work)
            .args(["push", "-q", bare.to_str().unwrap(), "main"])
            .status()
            .unwrap()
            .success()
    );
    a.until_kit(&edited);
    a.publish(&requested(2));

    assert_eq!(
        remembered(&a.claude_args(1)),
        [(
            "kit-fact.md".to_owned(),
            "The kit moved back to git.".to_owned()
        )],
        "the kit took the name over once its history held the accepted text"
    );
    a.publish(&memories_day("2026-11-23T06:00:00Z"));
    assert_eq!(
        a.until_actions(2)[1][4],
        "unchanged",
        "the pull request proposes the candidate's text no more"
    );
    assert_eq!(
        a.until_candidates(|candidates| candidates.len() == 1)[0]["state"],
        "accepted",
        "the candidate stays as history"
    );
}

#[test]
fn the_daily_pull_request_writes_the_kits_index_of_every_memory_for_interactive_sessions() {
    let mut a = runner("memories-index", "a", None);
    a.kit_repo();
    a.memories_pr();
    let toml = a.dir.join("factory/factory.toml");
    let kit = fs::read_to_string(&toml).unwrap();
    fs::write(&toml, format!("{kit}index = \"claude/MEMORY.md\"\n")).unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[json!([
        remember("release-day", "Releases go out on Tuesdays."),
        ask()
    ])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let candidates = a.until_candidates(|candidates| {
        candidates.len() == 1 && candidates[0]["state"] == "pending"
    });
    a.decide(
        "accept",
        &candidate(
            &candidates,
            "release-day",
            Some("Releases go out on Tuesdays."),
        ),
    );
    a.publish(&memories_day("2026-11-22T06:00:00Z"));

    assert_eq!(a.until_actions(1)[0][4], "opened");
    assert_eq!(
        a.kit_git(&["show", "priory/memories:claude/MEMORY.md"])
            .expect("the index is in the commit"),
        "# Memories\n\nWhat the factory learned, one fact per file in `../memories/`, beside this \
         file. Read a memory's file when its description fits your task. Priory writes this index \
         with each pull request of accepted memories.\n\n\
         - kit-fact.md: What the kit knows.\n\
         - release-day.md: What release-day says.\n"
    );
    let pushed = a.kit_git(&["rev-parse", "priory/memories"]).unwrap();
    assert!(
        git(&a.dir.join("kit.git"))
            .args(["update-ref", "refs/heads/main", pushed.trim()])
            .status()
            .unwrap()
            .success()
    );
    a.publish(&memories_day("2026-11-23T06:00:00Z"));
    assert_eq!(
        a.until_actions(2)[1][4],
        "unchanged",
        "a merged index changes nothing"
    );
}
