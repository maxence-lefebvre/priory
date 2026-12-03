use super::*;

#[test]
fn a_green_plan_no_person_reads_passes_the_critic_first_and_its_refusal_reaches_the_agent() {
    let mut setup = Setup::with_workflow("critic-green", CRITICIZED);
    critic(
        &setup,
        &["fail\nThe plan names no test.", "pass\nThe plan is sound."],
    );
    setup.calls(&[graded("green"), graded("green"), result("passed")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    assert!(
        setup.typed()[1].starts_with(
            "The gate refused outcome green. asked: The plan names no test.. Fix it, then send the result again."
        ),
        "{:?}",
        setup.typed()
    );
    let prompts = judge_prompts(&setup);
    assert_eq!(prompts.len(), 12);
    assert!(prompts[10].contains("Plan: add a flag"), "{}", prompts[10]);
    assert!(!prompts[10].contains("<diff"), "{}", prompts[10]);
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][2], &runs[1][2]], ["plan", "implement"]);
}

#[test]
fn the_critic_grades_no_plan_a_person_reads() {
    let mut setup = intervened("critic-plan", CRITICIZED, "plan", "");
    critic(&setup, &["fail\nThe plan names no test."]);
    setup.calls(&[graded("green")]);
    setup.publish(&requested(42));

    setup.start();

    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        asks[0][3],
        "plan: approve the plan graded green? Plan: add a flag"
    );
    assert_eq!(
        judge_prompts(&setup).len(),
        10,
        "only the calibration called it"
    );
}

#[test]
fn the_critic_grades_no_plan_whose_grade_leads_to_a_human_step() {
    let mut setup = Setup::with_workflow("critic-human", CRITICIZED);
    critic(&setup, &["fail\nThe plan names no test."]);
    setup.calls(&[graded("red")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        judge_prompts(&setup).len(),
        10,
        "only the calibration called it"
    );
}

const LESSONED: &str = r#"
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
options = ["open", "rejected"]
next = { open = "open-pr", rejected = "implement" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
next = { opened = "done", failed = "stop" }
"#;

#[test]
fn a_rejected_approval_with_a_note_proposes_a_lesson_scoped_to_its_step() {
    let setup = asked_to_open("lesson-proposed", LESSONED);

    let answered = setup.priory(&[
        "answer",
        "1",
        "rejected: the pull request has no test",
        "--revision",
        "1",
    ]);

    assert!(answered.status.success(), "{answered:?}");
    let candidates = setup.until_candidates(|candidates| {
        candidates
            .first()
            .is_some_and(|candidate| candidate["state"] == "pending")
    });
    assert_eq!(candidates.len(), 1, "{candidates:?}");
    let lesson = &candidates[0];
    assert_eq!(lesson["name"], "lesson-approve-pr-1");
    assert_eq!(lesson["step"], "implement/approve-pr");
    assert_eq!(
        lesson["description"],
        "What a person rejected at step approve-pr of workflow implement, and why. Read it before you send work to that step."
    );
    assert_eq!(
        lesson["text"],
        "A person answered rejected at step approve-pr: the pull request has no test"
    );
}

#[test]
fn a_result_that_repeats_a_lesson_goes_back_to_the_agent_once_before_the_approval_ask() {
    let mut setup = Setup::with_workflow("pre-review-refuses", LESSONED);
    pre_review(
        &setup,
        LESSON_TESTS,
        &["fail\nIt adds no test, which the lesson asks for."],
    );
    setup.calls(&[passed_with_evidence(), passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        setup.typed()[1],
        format!(
            "Before step approve-pr asks a person, the pre-review found outcome passed repeats a lesson. asked: It adds no test, which the lesson asks for.. The lessons kept for that step:\n- lesson-tests: Every pull request needs a test.\nFix it, then send the result again: it then goes to the person.\n{IMPLEMENT_ENDING}\n"
        )
    );
    let prompts = judge_prompts(&setup);
    assert_eq!(
        prompts.len(),
        11,
        "the second result reaches the ask unjudged"
    );
    assert!(prompts[10].contains("<lessons id="), "{}", prompts[10]);
    assert!(
        prompts[10].contains("- lesson-tests: Every pull request needs a test."),
        "{}",
        prompts[10]
    );
    assert_eq!(results(&setup), 1, "the refused result is never stored");
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn an_agent_that_forgets_a_lesson_still_gets_its_pre_review() {
    let mut setup = Setup::with_workflow("pre-review-forgotten", LESSONED);
    pre_review(
        &setup,
        LESSON_TESTS,
        &["fail\nIt adds no test, which the lesson asks for."],
    );
    setup.calls(&[
        json!([forget("lesson-tests"), passed_with_evidence()]),
        passed_with_evidence(),
    ]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    let prompts = judge_prompts(&setup);
    assert_eq!(prompts.len(), 11, "the pre-review read the lesson");
    assert!(
        prompts[10].contains("- lesson-tests: Every pull request needs a test."),
        "{}",
        prompts[10]
    );
}

#[test]
fn a_step_with_no_lesson_gets_no_pre_review() {
    let mut setup = Setup::with_workflow("pre-review-none", LESSONED);
    pre_review(
        &setup,
        RELEASE_DAY,
        &["fail\nIt adds no test, which the lesson asks for."],
    );
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        judge_prompts(&setup).len(),
        10,
        "only the calibration called it"
    );
}

#[test]
fn a_rejection_becomes_a_lesson_that_the_pre_review_reads_at_the_tasks_next_result() {
    rejected_then("pre-review-loop", passed_with_evidence());
}

#[test]
fn an_agent_that_forgets_its_rejections_lesson_still_gets_its_pre_review() {
    rejected_then(
        "pre-review-loop-forgotten",
        json!([forget("lesson-approve-pr-1"), passed_with_evidence()]),
    );
}

/// A result rejected with a note, then `next` as the agent's next turn: the pre-review reads the
/// rejection's lesson and sends that result back.
fn rejected_then(name: &str, next: serde_json::Value) {
    let mut setup = Setup::with_workflow(name, LESSONED);
    pre_review(&setup, RELEASE_DAY, &["fail\nIt still has no test."]);
    setup.calls(&[passed_with_evidence(), next, passed_with_evidence()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    let answered = setup.priory(&[
        "answer",
        "1",
        "rejected: the pull request has no test",
        "--revision",
        "1",
    ]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("asks", |rows| rows.first().is_some_and(|ask| ask[0] == "2"));
    let prompts = judge_prompts(&setup);
    assert_eq!(prompts.len(), 11, "{prompts:?}");
    assert!(
        prompts[10].contains(
            "- lesson-approve-pr-1: A person answered rejected at step approve-pr: the pull request has no test"
        ),
        "{}",
        prompts[10]
    );
    assert!(
        setup
            .typed()
            .iter()
            .any(|typed| typed.starts_with("Before step approve-pr asks a person")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn an_uncalibrated_pre_review_lets_the_result_reach_the_approval_ask_and_asks_nothing() {
    let (setup, asks) = uncalibrated_pre_review("pre-review-uncalibrated", LESSONED);

    assert!(asks[0][3].starts_with("approve-pr: "), "{asks:?}");
    let scores = gate_scores(&setup);
    assert_eq!(scores[0][1], json!("error"), "{scores:?}");
    assert!(!setup.dir.join("fake/handler-args.log").exists());
}

#[test]
fn a_step_that_gates_on_the_pre_review_judge_still_holds_the_result_while_uncalibrated() {
    let workflow = LESSONED.replace(
        "next = { passed = \"approve-pr\", failed = \"stop\" }",
        "next = { passed = \"approve-pr\", failed = \"stop\" }\ngate = { passed = [\"asked\"] }",
    );
    let (_setup, asks) = uncalibrated_pre_review("pre-review-uncalibrated-gate", &workflow);

    assert!(asks[0][3].contains("asked is not calibrated"), "{asks:?}");
}

/// Task 1 of `workflow`, whose `implement` step ends `passed`, with the uncalibrated judge `asked`
/// as the factory's pre-review and one lesson for `implement/approve-pr`. Returns its first ask.
fn uncalibrated_pre_review(name: &str, workflow: &str) -> (Setup, Vec<Vec<String>>) {
    let mut setup = Setup::with_workflow(name, workflow);
    judge_scorer(&setup, "0.8");
    let file = setup.dir.join("factory/scorers/asked.toml");
    let toml = fs::read_to_string(&file).unwrap();
    fs::write(&file, toml.replace("on = \"diff\"", "on = \"result\"")).unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\npre_review = \"asked\"\n",
    )
    .unwrap();
    let memories = setup.dir.join("factory/memories");
    fs::create_dir_all(&memories).unwrap();
    fs::write(memories.join("lesson-tests.md"), LESSON_TESTS).unwrap();
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    let asks = setup.until("asks", |rows| rows.len() == 1);
    (setup, asks)
}
