use super::super::tests::Setup;
use super::*;
use serde_json::{Value, json};
use std::fs;

const PLAN: &str = "# Plan\n- carry an approval over\n";
const APPROVE: &str = "Approve as is";

fn document(path: &str, hash: &str) -> Approved {
    Approved {
        path: path.to_owned(),
        hash: hash.to_owned(),
        cut: false,
    }
}

impl Setup {
    /// Task 1 at `approve-plan`, whose `approved` option takes an earlier approval, with a fresh
    /// `.priory/plan.md` of `plan`.
    fn carrying(name: &str, plan: &str) -> Setup {
        let mut setup = Setup::new(name);
        let flow = &mut setup.factory.workflows.get_mut("groom").unwrap().value;
        let step = flow.steps.iter_mut().find(|step| step.id == "approve-plan");
        step.unwrap().approves_plan = Some("approved".to_owned());
        setup.write("plan.md", plan, 0);
        setup
    }

    /// Ask 1: a session's outside ask that attaches `files`, each a name and its text, from its own
    /// folder, with `APPROVE` marked as approving the plan, and `fields` over those.
    fn asked_in(db: &mut Connection, folder: &Path, files: &[(&str, &str)], fields: Value) {
        fs::create_dir_all(folder).unwrap();
        for (name, text) in files {
            fs::write(folder.join(name), text).unwrap();
        }
        let names: Vec<&str> = files.iter().map(|(name, _)| *name).collect();
        let mut arguments = json!({
            "question": "Build this plan?",
            "options": [APPROVE, "Approve with these changes", "Do not build it"],
            "approves": [APPROVE], "repo": "acme/shop", "plans": names,
        });
        for (field, value) in fields.as_object().into_iter().flatten() {
            arguments[field] = value.clone();
        }
        let stored = crate::tools::ask_outside(db, "plan.ok", &arguments, Some(folder), &[]);
        assert!(stored.unwrap().is_ok());
    }

    fn asked(&mut self, files: &[(&str, &str)], fields: Value) {
        let folder = self.home().join("session");
        Setup::asked_in(&mut self.db, &folder, files, fields);
    }

    /// A request for key `key` that names ask 1 of `runner`, read on this machine, which binds it
    /// when it holds the ask, and kept for task 1.
    fn requested_by(&mut self, key: &str, runner: Option<&str>) {
        let approved = ApprovedBy {
            runner: runner.map(str::to_owned),
            ask: 1,
        };
        self.requested_as(&request(key, &approved), &approved);
    }

    /// The request `message`, which names `approved`, read on this machine and kept for task 1.
    fn requested_as(&mut self, message: &herdr_bus::Message, approved: &ApprovedBy) {
        let me = crate::runners::me(&self.db).unwrap();
        let tx = self.db.transaction().unwrap();
        bind(&tx, message, me.as_deref()).unwrap();
        requested(&tx, 1, Some(approved), &message.id.to_string()).unwrap();
        tx.commit().unwrap();
    }

    /// A live run of task 1's `implement` step, as a start that succeeded leaves.
    fn building(&self) {
        self.db
            .execute(
                "INSERT INTO runs (task, step, agent, tmux, session)
                 VALUES (1, 'implement', 'implementer', 'priory-1', 'build-1')",
                [],
            )
            .unwrap();
    }

    /// The text of the approval step's ask, or None when the step passed with no ask.
    fn step_ask(&self) -> Option<String> {
        self.db
            .query_row(
                "SELECT coalesce(text, '') FROM asks WHERE kind = 'step' ORDER BY id DESC",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap()
    }

    /// Raises the approval step and returns why it asked, or None when it passed.
    fn judged(&mut self) -> Option<String> {
        self.raise();
        let asked = self.step_ask();
        assert_eq!(self.step() == "implement", asked.is_none(), "{asked:?}");
        asked
    }

    /// Asserts that the approval step asked and says `why`, after any document it cannot show.
    fn asks_because(&mut self, why: &str) {
        let text = self.judged().expect("the step asks");
        assert!(
            text.split("\n\n").any(|part| part.starts_with(why)),
            "{text}"
        );
    }
}

/// A task request of key `key` that names `approved`.
fn request(key: &str, approved: &ApprovedBy) -> herdr_bus::Message {
    herdr_bus::Message::new(
        crate::route::TASK_REQUESTED,
        json!({ "key": key, "workflow": "groom", "approved_by": approved }),
    )
}

/// Task 1, its plan approved word for word in ask 1 and requested with it, before its step asks.
fn approved(name: &str) -> Setup {
    let mut setup = Setup::carrying(name, PLAN);
    setup.asked(&[("plan-for-review.md", PLAN)], json!({}));
    setup.answer_with(1, APPROVE).unwrap();
    setup.requested_by("cli:7", None);
    setup
}

#[test]
fn a_plan_approved_word_for_word_passes_its_step_with_no_ask_and_says_so() {
    let mut setup = approved("carry-passes");

    assert_eq!(setup.judged(), None);

    let task = crate::listing::task(&setup.db, 1).unwrap().unwrap();
    let carried = &task["plan_carried"][0];
    let today = priory_runtime::clock::wall().strftime("%-d %b").to_string();
    assert_eq!(
        (&carried["line"], &carried["ask_id"], &carried["target"]),
        (
            &json!(format!("Plan approved in ask 1 on {today}, unchanged")),
            &json!("1"),
            &json!("implement")
        ),
        "{task}"
    );
    assert_eq!(carried["documents"][0]["path"], ".priory/plan.md");
}

#[test]
fn only_a_persons_answer_carries_over() {
    for by in ["autopilot", "auto", "agent:lead", "session:t9"] {
        let mut setup = approved(&format!("carry-by-{}", by.replace(':', "-")));
        setup
            .db
            .execute("UPDATE asks SET answered_by = ?1 WHERE id = 1", [by])
            .unwrap();

        setup.asks_because(&format!(
            "Ask 1 was answered by {by}, not by a person, so its approval does not carry over."
        ));
    }
}

#[test]
fn an_answer_the_asker_did_not_mark_or_that_came_with_words_never_carries_over() {
    let mut unmarked = Setup::carrying("carry-unmarked", PLAN);
    unmarked.asked(&[("plan-for-review.md", PLAN)], json!({}));
    unmarked
        .answer_with(1, "Approve with these changes")
        .unwrap();
    unmarked.requested_by("cli:7", None);
    unmarked.asks_because(
        "The answer to ask 1, \"Approve with these changes\", is no option its asker marked",
    );

    let mut commented = approved("carry-commented");
    commented
        .db
        .execute(
            "INSERT INTO ask_comments (ask, revision, file, first, last, quote, body)
             VALUES (1, 1, 'plan-for-review.md', 2, 2, '- carry', 'Why?')",
            [],
        )
        .unwrap();
    commented.asks_because("The answer to ask 1 came with written comments or a redirect");
}

#[test]
fn a_withdrawn_or_unanswered_ask_carries_nothing_over() {
    let mut withdrawn = approved("carry-withdrawn");
    withdrawn
        .db
        .execute("UPDATE asks SET withdrawn = 1 WHERE id = 1", [])
        .unwrap();
    withdrawn.asks_because("Ask 1 was withdrawn, so its approval does not carry over.");

    // A held answer that the person undid never set one.
    let mut open = Setup::carrying("carry-open", PLAN);
    open.asked(&[("plan-for-review.md", PLAN)], json!({}));
    open.requested_by("cli:7", None);
    open.asks_because("Ask 1 has no answer, so no approval carries over.");
}

#[test]
fn a_changed_added_gone_cut_or_unreadable_document_asks_and_names_it() {
    let today = priory_runtime::clock::wall().strftime("%-d %b").to_string();
    let since =
        |change: &str| format!("You approved a plan for this in ask 1 on {today}, and {change}.");

    let mut changed = approved("carry-changed");
    changed.write("plan.md", "# Plan\n- carry it over twice\n", 0);
    changed.asks_because(&since(".priory/plan.md changed since"));

    let mut added = approved("carry-added");
    added.write("brief.md", "# Brief\n", 0);
    added.asks_because(&since(".priory/brief.md appeared since"));

    let mut gone = Setup::carrying("carry-gone", PLAN);
    gone.asked(&[("plan.md", PLAN), ("brief.md", "# Brief\n")], json!({}));
    gone.answer_with(1, APPROVE).unwrap();
    gone.requested_by("cli:7", None);
    gone.asks_because(&since("brief.md is not in this task's plan"));

    let long = format!("# Plan\n{}\n", "x".repeat(70 * 1024));
    let mut cut = Setup::carrying("carry-cut", &long);
    cut.asked(&[("plan.md", &long)], json!({}));
    cut.answer_with(1, APPROVE).unwrap();
    cut.requested_by("cli:7", None);
    cut.asks_because(&since(
        "that ask cut plan.md at 64 KB, so not all of it was read",
    ));

    let mut unreadable = approved("carry-unreadable");
    let plan = unreadable.worktree().join(".priory/plan.md");
    fs::remove_file(&plan).unwrap();
    std::os::unix::fs::symlink(unreadable.home().join("session/plan-for-review.md"), &plan)
        .unwrap();
    unreadable.asks_because(&since("Priory cannot read .priory/plan.md now"));
}

#[test]
fn another_repository_or_an_old_approval_asks() {
    let mut other = Setup::carrying("carry-repository", PLAN);
    other.asked(&[("plan.md", PLAN)], json!({ "repo": "acme/other" }));
    other.answer_with(1, APPROVE).unwrap();
    other.requested_by("cli:7", None);
    other.asks_because(
        "Ask 1 approved a plan for acme/other, and this task works in acme/shop, so its approval does not carry over.",
    );

    let mut old = approved("carry-old");
    old.db
        .execute(
            "UPDATE asks SET answered = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-73 hours')",
            [],
        )
        .unwrap();
    old.asks_because("You approved a plan for this in ask 1 on ");
    assert!(old.step_ask().unwrap().contains("more than 72 hours ago"));
}

#[test]
fn an_approval_carries_over_once_to_the_first_request_that_named_it() {
    let mut second = Setup::carrying("carry-second", PLAN);
    second.asked(&[("plan.md", PLAN)], json!({}));
    second.answer_with(1, APPROVE).unwrap();
    second.requested_by("cli:6", None);
    second.requested_by("cli:7", None);

    second.asks_because(
        "The approval in ask 1 carries over to cli:6, the first request that named it, not to this task.",
    );

    // `--again` sends a later request with the same key, which another runner may hold.
    let mut again = Setup::carrying("carry-again", PLAN);
    again.asked(&[("plan.md", PLAN)], json!({}));
    again.answer_with(1, APPROVE).unwrap();
    again.requested_by("cli:7", None);
    again.requested_by("cli:7", None);

    again.asks_because(
        "The approval in ask 1 carries over to the first request for cli:7, and this task came from a later one",
    );
}

#[test]
fn an_approval_bound_to_a_request_that_made_no_task_carries_over_to_the_next_one() {
    let mut setup = Setup::carrying("carry-unmade", PLAN);
    setup.asked(&[("plan.md", PLAN)], json!({}));
    setup.answer_with(1, APPROVE).unwrap();
    let approved = ApprovedBy {
        runner: None,
        ask: 1,
    };
    let joined = request("cli:7", &approved);
    setup.requested_as(&joined, &approved);
    // It joined an active task of its key, so it made none.
    setup
        .db
        .execute(
            "INSERT INTO inbox (id, type, time, data, links, outcome)
             VALUES (?1, ?2, '2026-11-01T00:00:00Z', '{}', '[]', 'coalesced')",
            params![joined.id.to_string(), crate::route::TASK_REQUESTED],
        )
        .unwrap();
    setup.requested_by("cli:7", None);

    assert_eq!(setup.judged(), None);
}

#[test]
fn a_step_that_marks_no_approving_option_asks() {
    let mut setup = approved("carry-unmarked-step");
    let flow = &mut setup.factory.workflows.get_mut("groom").unwrap().value;
    let step = flow.steps.iter_mut().find(|step| step.id == "approve-plan");
    step.unwrap().approves_plan = None;

    setup.asks_because("Step approve-plan marks no option that approves a plan as it stands");
}

#[test]
fn an_edit_between_the_check_and_the_builds_start_brings_the_ask_back() {
    let mut setup = approved("carry-edited");
    assert_eq!(setup.judged(), None);
    assert_eq!(setup.queued().len(), 1);
    setup.write("plan.md", "# Plan\n- something else\n", 0);

    let back = recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap();

    assert_eq!(back, Again::Asks(None));
    assert_eq!(setup.step(), "approve-plan");
    let state: String = setup
        .db
        .query_row("SELECT state FROM outbox", [], |row| row.get(0))
        .unwrap();
    assert_eq!(state, "withdrawn");
    let text = setup.step_ask().unwrap();
    assert!(
        text.starts_with("You approved a plan for this in ask 1 on ")
            && text.contains(", and .priory/plan.md changed since."),
        "{text}"
    );
    let task = crate::listing::task(&setup.db, 1).unwrap().unwrap();
    assert_eq!(task["plan_carried"][0]["broken"], true, "{task}");
}

#[test]
fn an_unchanged_plan_at_the_builds_start_lets_it_start_once() {
    let mut setup = approved("carry-unedited");
    assert_eq!(setup.judged(), None);

    assert_eq!(
        recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap(),
        Again::Holds
    );
    setup.building();
    started(&setup.db, 1).unwrap();
    setup.write("plan.md", "# Plan\n- edited once it started\n", 0);
    assert_eq!(
        recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap(),
        Again::Holds
    );
    assert_eq!(setup.step(), "implement");
}

#[test]
fn another_runners_approval_carries_over_once_its_post_and_binding_arrived() {
    let posted = |name: &str, bound: bool| -> Setup {
        let mut setup = Setup::carrying(name, PLAN);
        setup
            .db
            .execute("INSERT INTO runner (id, name) VALUES (1, 'server')", [])
            .unwrap();
        let mut desk = crate::state::memory();
        desk.execute("INSERT INTO runner (id, name) VALUES (1, 'desk')", [])
            .unwrap();
        let folder = setup.home().join("desk");
        Setup::asked_in(&mut desk, &folder, &[("plan.md", PLAN)], json!({}));
        let trace = super::super::tests::trace_of(&setup.factory);
        let answer = crate::tools::Called {
            write: crate::tools::Answer {
                ask: 1,
                text: APPROVE.to_owned(),
                revision: 1,
                run: false,
                by: "serve".to_owned(),
                comments: Vec::new(),
            },
            call: None,
        };
        crate::tools::answer(&mut desk, &answer, &trace, &|_, _| None)
            .unwrap()
            .unwrap();
        let approved = ApprovedBy {
            runner: Some("desk".to_owned()),
            ask: 1,
        };
        // Every runner reads the same request message.
        let message = request("cli:7", &approved);
        if bound {
            let tx = desk.transaction().unwrap();
            bind(&tx, &message, Some("desk")).unwrap();
            tx.commit().unwrap();
        }
        let listed = crate::listing::ask(&desk, 1).unwrap().unwrap();
        setup
            .db
            .execute(
                "INSERT INTO remote_asks (runner, ask, version, data) VALUES ('desk', 1, 1, ?1)",
                [listed.to_string()],
            )
            .unwrap();
        setup.requested_as(&message, &approved);
        setup
    };

    let mut unposted = Setup::carrying("carry-unposted", PLAN);
    unposted
        .db
        .execute("INSERT INTO runner (id, name) VALUES (1, 'server')", [])
        .unwrap();
    unposted.requested_by("cli:7", Some("desk"));
    unposted.asks_because("Runner desk has not posted ask 1 here yet");

    posted("carry-unbound", false)
        .asks_because("The runner that holds ask 1 has not bound its approval to this task yet");

    let mut carried = posted("carry-mirrored", true);
    assert_eq!(carried.judged(), None);
    let task = crate::listing::task(&carried.db, 1).unwrap().unwrap();
    assert_eq!(task["plan_carried"][0]["ask_id"], "desk:1", "{task}");
}

#[test]
fn the_same_contents_under_other_names_are_unchanged() {
    let approved = [document("plan-for-review.md", "a")];
    let now = [document(".priory/plan.md", "a")];
    assert_eq!(changed(&approved, &now), None);
}

#[test]
fn each_difference_names_its_document() {
    let approved = [document("plan.md", "a")];
    let cases = [
        (
            vec![document(".priory/plan.md", "b")],
            ".priory/plan.md changed since",
        ),
        (
            vec![
                document(".priory/plan.md", "a"),
                document(".priory/brief.md", "c"),
            ],
            ".priory/brief.md appeared since",
        ),
        (vec![], "this task's plan step wrote no plan file"),
    ];
    for (now, said) in cases {
        assert_eq!(changed(&approved, &now).as_deref(), Some(said));
    }
    let unread = [document("plan.md", "unreadable")];
    assert!(changed(&unread, &[document("plan.md", "unreadable")]).is_some());
}

#[test]
fn approval_names_resolve_to_a_runner_and_a_number() {
    assert_eq!(
        ApprovedBy::parse("desk:893"),
        Some(ApprovedBy {
            runner: Some("desk".to_owned()),
            ask: 893
        })
    );
    assert_eq!(
        ApprovedBy::parse("893").map(|named| named.runner),
        Some(None)
    );
    for name in ["cache.ship", ":893", "desk:", "0", "-3"] {
        assert_eq!(ApprovedBy::parse(name), None, "{name}");
    }
}

#[test]
fn a_carried_approval_is_never_the_approval_of_the_irreversible_step_it_leads_to() {
    let mut setup = approved("carry-irreversible");
    let flow = &mut setup.factory.workflows.get_mut("groom").unwrap().value;
    let step = flow.steps.iter_mut().find(|step| step.id == "implement");
    let step = step.unwrap();
    step.effect = priory_factory::factory::Effect::Irreversible;
    step.autonomous = Some("draft pull requests only".to_owned());

    assert_eq!(setup.judged(), None);

    let approvals: i64 = setup
        .db
        .query_row("SELECT count(*) FROM approvals", [], |row| row.get(0))
        .unwrap();
    assert_eq!((setup.step().as_str(), approvals), ("implement", 0));
}

#[test]
fn a_plan_row_an_older_release_wrote_carries_nothing_and_still_lists() {
    let mut setup = approved("carry-old-row");
    setup
        .db
        .execute("UPDATE ask_attachments SET contents = '{}'", [])
        .unwrap();

    assert_eq!(approval(&setup.db, 1).unwrap(), None);
    assert!(crate::listing::ask(&setup.db, 1).unwrap().is_some());
    setup.asks_because("Ask 1 showed no plan, so it approved none to carry over.");
}

#[test]
fn a_plan_of_exactly_the_shown_size_is_read_whole_and_carries_over_to_the_start() {
    let plan = format!("# Plan\n{}", "x".repeat(super::super::SHOWN - 7));
    assert_eq!(plan.len(), super::super::SHOWN);
    let mut setup = Setup::carrying("carry-whole", &plan);
    setup.asked(&[("plan.md", &plan)], json!({}));
    setup.answer_with(1, APPROVE).unwrap();
    setup.requested_by("cli:7", None);

    assert_eq!(setup.judged(), None);
    assert_eq!(
        recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap(),
        Again::Holds
    );
}

#[test]
fn an_approval_named_by_number_resolves_on_this_runner_or_in_its_mirror() {
    let setup = approved("carry-resolve");
    let ours = |runner: Option<&str>| ApprovedBy {
        runner: runner.map(str::to_owned),
        ask: 1,
    };
    assert_eq!(resolve(&setup.db, "1"), Ok(ours(None)));
    assert_eq!(resolve(&setup.db, "plan.ok"), Ok(ours(None)));
    assert!(resolve(&setup.db, "7").unwrap_err().contains("holds ask 7"));

    setup
        .db
        .execute_batch(
            "INSERT INTO runner (id, name) VALUES (1, 'server');
             INSERT INTO remote_asks (runner, ask, version, data)
             VALUES ('desk', 5, 1, '{\"id\":\"desk:5\"}');",
        )
        .unwrap();
    assert_eq!(resolve(&setup.db, "server:1"), Ok(ours(Some("server"))));
    assert_eq!(resolve(&setup.db, "1"), Ok(ours(Some("server"))));
    assert_eq!(
        resolve(&setup.db, "desk:5"),
        Ok(ApprovedBy {
            runner: Some("desk".to_owned()),
            ask: 5
        })
    );
    assert!(resolve(&setup.db, "desk:6").is_err());
    assert!(resolve(&setup.db, "server:7").is_err());
}

#[test]
fn a_start_that_failed_checks_again_at_the_next_attempt() {
    let mut setup = approved("carry-failed-start");
    assert_eq!(setup.judged(), None);
    assert_eq!(
        recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap(),
        Again::Holds
    );
    // The start failed, so no run is live and `started` notes nothing.
    started(&setup.db, 1).unwrap();
    setup.write("plan.md", "# Plan\n- edited after the failed start\n", 0);

    assert_eq!(
        recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap(),
        Again::Asks(None)
    );
    assert_eq!(setup.step(), "approve-plan");
}

#[test]
fn a_withdrawn_or_changed_answer_before_the_build_starts_brings_the_ask_back() {
    let cases = [
        (
            "withdrawn",
            "UPDATE asks SET withdrawn = 1 WHERE id = 1",
            "Ask 1 was withdrawn",
        ),
        (
            "changed",
            "UPDATE asks SET answered = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+1 minute')",
            "The answer to ask 1 changed after its approval carried over",
        ),
    ];
    for (name, change, why) in cases {
        let mut setup = approved(&format!("carry-answer-{name}"));
        assert_eq!(setup.judged(), None);
        setup.db.execute(change, []).unwrap();

        assert_eq!(
            recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap(),
            Again::Asks(None)
        );
        let text = setup.step_ask().unwrap();
        assert!(text.starts_with(why), "{name}: {text}");
    }
}

#[test]
fn a_person_asked_again_closes_the_older_carry() {
    let mut setup = approved("carry-closed");
    assert_eq!(setup.judged(), None);
    // The step asks again for another reason, and the person approves the edited plan there.
    setup.write("plan.md", "# Plan\n- the edit the person approved\n", 0);
    let tx = setup.db.transaction().unwrap();
    closed(&tx, 1).unwrap();
    tx.commit().unwrap();

    assert_eq!(
        recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap(),
        Again::Holds
    );
    assert_eq!(setup.step(), "implement");
    // Its thread line no longer says the plan is the one shown.
    let task = crate::listing::task(&setup.db, 1).unwrap().unwrap();
    let carried = &task["plan_carried"][0];
    assert_eq!(carried["closed"], true, "{task}");
    let line = carried["line"].as_str().unwrap();
    assert!(line.ends_with(", then asked again"), "{line}");
}

impl Setup {
    /// The id of task 1's live run of `implement`, after `building`.
    fn build_run(&self) -> i64 {
        self.db
            .query_row("SELECT id FROM runs WHERE session = 'build-1'", [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    /// The id of task 1's queued prompt.
    fn queued_prompt(&self) -> i64 {
        self.db
            .query_row(
                "SELECT id FROM outbox WHERE state = 'queued' ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }
}

#[test]
fn a_compaction_pasted_before_the_builds_prompt_leaves_the_check_to_that_prompt() {
    let mut setup = approved("carry-compacted");
    assert_eq!(setup.judged(), None);
    setup.building();
    let prompt = setup.queued_prompt();

    pasted(&setup.db, setup.build_run(), true).unwrap();
    setup.write("plan.md", "# Plan\n- edited while it compacted\n", 0);

    assert!(matches!(
        retyped(&mut setup.db, prompt, &setup.factory).unwrap(),
        Again::Asks(_)
    ));
    assert_eq!(setup.step(), "approve-plan");
}

#[test]
fn a_persons_words_merged_into_a_withdrawn_prompt_wait_for_the_next_run_once() {
    let mut setup = approved("carry-said");
    assert_eq!(setup.judged(), None);
    setup.building();
    let prompt = setup.queued_prompt();
    let said = "Keep the old name.";
    setup
        .db
        .execute(
            "INSERT INTO says (outbox, said) VALUES (?1, ?2)",
            rusqlite::params![prompt, said],
        )
        .unwrap();
    setup
        .db
        .execute(
            "INSERT INTO say_speakers (outbox, task) VALUES (?1, NULL)",
            [prompt],
        )
        .unwrap();
    setup.write("plan.md", "# Plan\n- edited before the paste\n", 0);

    assert!(matches!(
        retyped(&mut setup.db, prompt, &setup.factory).unwrap(),
        Again::Asks(_)
    ));

    let kept: Vec<(String, String)> = {
        let mut statement = setup
            .db
            .prepare(
                "SELECT outbox.state, says.said FROM says JOIN outbox ON outbox.id = says.outbox",
            )
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_ne!(kept[0].0, "withdrawn", "{kept:?}");
    assert_eq!(kept[0].1, said);
}

#[test]
fn words_in_a_prompt_already_typed_are_not_given_back() {
    let mut setup = approved("carry-typed");
    assert_eq!(setup.judged(), None);
    setup.building();
    let typed = setup.queued_prompt();
    // The carried prompt was typed, and its paste ended unsure: the run may have read it.
    setup
        .db
        .execute(
            "UPDATE outbox SET state = 'attempted' WHERE id = ?1",
            [typed],
        )
        .unwrap();
    setup
        .db
        .execute(
            "INSERT INTO says (outbox, said) VALUES (?1, 'Keep the old name.')",
            [typed],
        )
        .unwrap();
    setup
        .db
        .execute(
            "INSERT INTO outbox (task, text) VALUES (1, 'A later prompt')",
            [],
        )
        .unwrap();
    let later = setup.queued_prompt();
    setup.write("plan.md", "# Plan\n- edited before the next paste\n", 0);

    assert!(matches!(
        retyped(&mut setup.db, later, &setup.factory).unwrap(),
        Again::Asks(_)
    ));
    let owners: Vec<i64> = {
        let mut statement = setup.db.prepare("SELECT outbox FROM says").unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(owners, [typed]);
}

#[test]
fn a_build_whose_prompt_its_run_confirmed_has_started() {
    let mut setup = approved("carry-confirmed");
    assert_eq!(setup.judged(), None);
    setup.building();
    let run = setup.build_run();
    // The paste ended unsure, or the daemon stopped before it noted it, and the hook confirmed.
    setup
        .db
        .execute(
            "UPDATE outbox SET state = 'confirmed', run = ?1,
               confirmed = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+1 second')",
            [run],
        )
        .unwrap();
    setup.write("plan.md", "# Plan\n- edited by the build\n", 0);
    setup
        .db
        .execute(
            "INSERT INTO outbox (task, text) VALUES (1, 'A later say')",
            [],
        )
        .unwrap();
    let later = setup.queued_prompt();

    assert_eq!(
        retyped(&mut setup.db, later, &setup.factory).unwrap(),
        Again::Holds
    );
    assert_eq!(setup.step(), "implement");
}

#[test]
fn the_step_asks_when_another_runners_post_has_no_approval_or_a_null_one() {
    let cases = [
        (
            "carry-old-runner",
            json!({ "id": "desk:1" }),
            "Runner desk runs a release that posts no approval, so the approval in ask 1 does not carry over.",
        ),
        (
            "carry-null-approval",
            json!({ "id": "desk:1", "approval": null }),
            "Ask 1 showed no plan, so it approved none to carry over.",
        ),
        (
            "carry-odd-approval",
            json!({ "id": "desk:1", "approval": { "revision": "one" } }),
            "Runner desk posted an approval of ask 1 that this release cannot read",
        ),
    ];
    for (name, data, why) in cases {
        let mut setup = Setup::carrying(name, PLAN);
        setup
            .db
            .execute("INSERT INTO runner (id, name) VALUES (1, 'server')", [])
            .unwrap();
        setup
            .db
            .execute(
                "INSERT INTO remote_asks (runner, ask, version, data) VALUES ('desk', 1, 1, ?1)",
                [data.to_string()],
            )
            .unwrap();
        setup.requested_by("cli:7", Some("desk"));

        setup.asks_because(why);
    }
}

#[test]
fn a_fault_in_the_check_makes_the_step_ask() {
    let mut setup = approved("carry-fault");
    setup.db.execute_batch("DROP TABLE plan_bindings").unwrap();

    setup.asks_because("Priory could not check the approval in ask 1, so it does not carry over.");
}

#[test]
fn a_run_names_only_an_ask_of_its_own_task() {
    let mut setup = Setup::carrying("carry-run-own", PLAN);
    setup.asked(&[("plan.md", PLAN)], json!({}));
    setup.building();
    let approved = ApprovedBy {
        runner: None,
        ask: 1,
    };

    let refused = foreign_to_run(&setup.db, Some("build-1"), &approved).unwrap_err();
    assert_eq!(
        refused,
        "--approved-by 1: a run names only an ask of its own task, and ask 1 is not task 1's"
    );
    assert!(
        foreign_to_run(&setup.db, None, &approved)
            .unwrap_err()
            .contains("sets no PRIORY_SESSION")
    );
    assert!(
        foreign_to_run(&setup.db, Some("build-9"), &approved)
            .unwrap_err()
            .contains("holds no run of session build-9")
    );
    setup
        .db
        .execute("UPDATE asks SET task = 1, kind = 'step' WHERE id = 1", [])
        .unwrap();
    assert_eq!(
        foreign_to_run(&setup.db, Some("build-1"), &approved),
        Ok(())
    );

    // On a runner, the ask's own runner's name names it too, and another runner's never does.
    setup
        .db
        .execute("INSERT INTO runner (id, name) VALUES (1, 'server')", [])
        .unwrap();
    let of = |runner: &str| ApprovedBy {
        runner: Some(runner.to_owned()),
        ask: 1,
    };
    assert_eq!(own(&setup.db, 1, &of("server")), Ok(true));
    assert_eq!(own(&setup.db, 1, &of("desk")), Ok(false));
    assert_eq!(own(&setup.db, 1, &approved), Ok(true));
}

#[test]
fn a_prompt_pasted_with_the_plan_unchanged_lets_the_build_go_on() {
    let mut setup = approved("carry-pasted");
    assert_eq!(setup.judged(), None);
    setup.building();
    let run: i64 = setup
        .db
        .query_row("SELECT id FROM runs WHERE session = 'build-1'", [], |row| {
            row.get(0)
        })
        .unwrap();

    pasted(&setup.db, run, false).unwrap();
    setup.write("plan.md", "# Plan\n- edited by the build\n", 0);

    assert_eq!(
        recheck(&mut setup.db, 1, "implement", &setup.factory).unwrap(),
        Again::Holds
    );
}

#[test]
fn an_answer_with_a_marked_option_says_it_approves_the_plan() {
    let mut setup = Setup::carrying("carry-confirms", PLAN);
    setup.asked(&[("plan.md", PLAN)], json!({}));

    assert_eq!(
        setup.answer_with(1, "Do not build it"),
        Ok("ask plan.ok answered".to_owned())
    );
    let mut marked = Setup::carrying("carry-confirms-marked", PLAN);
    marked.asked(&[("plan.md", PLAN)], json!({}));
    assert_eq!(
        marked.answer_with(1, APPROVE),
        Ok(format!("ask plan.ok answered: {APPROVES}"))
    );
}
