use super::*;

#[test]
fn a_github_trigger_names_its_repo() {
    let outcome = check(&factory(
        "github-repo",
        &with(
            "triggers/agent-label.toml",
            &TRIGGER.replace("repo = \"owner/repo\"\n", ""),
        ),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:2: a GitHub trigger needs `repo = \"owner/name\"`\n"
    );
}

#[test]
fn a_trigger_repo_that_could_leave_priorys_home_is_refused() {
    for repo in ["owner/..", "/tmp/x", "-x/y", "owner/a b"] {
        let outcome = check(&factory(
            "github-repo-escape",
            &with(
                "triggers/agent-label.toml",
                &TRIGGER.replace("owner/repo", repo),
            ),
        ));

        assert_eq!(outcome.code, 1, "{repo}");
        assert_eq!(
            outcome.stderr,
            "triggers/agent-label.toml:3: a GitHub trigger needs `repo = \"owner/name\"`\n",
            "{repo}"
        );
    }
}

#[test]
fn a_cli_trigger_repo_that_could_leave_priorys_home_is_refused() {
    let cli = "source = \"cli\"\nrepo = \"/tmp/victim\"\nworkflow = \"implement\"\n";
    let outcome = check(&factory("cli-repo-escape", &with("triggers/cli.toml", cli)));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/cli.toml:2: a trigger's `repo` is `owner/name`\n"
    );
}

#[test]
fn a_github_trigger_uses_a_supported_event_and_filter() {
    let trigger = TRIGGER
        .replace("issues.labeled", "issues.opened")
        .replace("key = \"issue.number\"", "key = \"issue.id\"");

    let outcome = check(&factory(
        "github-on",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:5: `filter` works only with `on = \"*.labeled\"`, on `label`\n\
         triggers/agent-label.toml:7: a GitHub trigger's `key` is `issue.number`\n"
    );
}

#[test]
fn backfill_is_a_boolean() {
    let trigger = format!("{TRIGGER}backfill = \"yes\"\n");

    let outcome = check(&factory(
        "backfill-type",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.starts_with("triggers/agent-label.toml:8:")
            && outcome.stderr.contains("expected a boolean"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn only_a_github_linear_or_slack_trigger_has_backfill() {
    let trigger =
        "source = \"email\"\non = \"message\"\nworkflow = \"implement\"\nbackfill = true\n";

    let outcome = check(&factory(
        "backfill-source",
        &with("triggers/agent-label.toml", trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:4: only a GitHub, Linear or Slack trigger has `backfill`\n"
    );
}

#[test]
fn only_a_github_feedback_trigger_has_closed() {
    let feedback = "source = \"github\"\nrepo = \"owner/repo\"\non = \"pull_request.comment\"\n\
        filter = { author = \"sam\" }\nworkflow = \"implement\"\nkey = \"pull_request.number\"\nclosed = true\n";
    let labeled = format!("{TRIGGER}closed = true\n");

    let taken = check(&factory(
        "closed-feedback",
        &with("triggers/agent-label.toml", feedback),
    ));
    let refused = check(&factory(
        "closed-labeled",
        &with("triggers/agent-label.toml", &labeled),
    ));

    assert_eq!(taken.code, 0, "{}", taken.stderr);
    assert_eq!(refused.code, 1);
    assert!(
        refused.stderr.ends_with(
            "only a GitHub `pull_request.comment`, `pull_request_review_comment`, `pull_request_review.submitted` trigger has `closed`\n"
        ),
        "{}",
        refused.stderr
    );
}

#[test]
fn a_pull_request_trigger_starts_from_opened_or_labeled() {
    let labeled = TRIGGER
        .replace("issues.labeled", "pull_request.labeled")
        .replace("issue.number", "pull_request.number");
    let opened = "source = \"github\"\nrepo = \"owner/repo\"\non = \"pull_request.opened\"\nworkflow = \"implement\"\nkey = \"pull_request.number\"\n";
    let mut files = with("triggers/agent-label.toml", &labeled);
    files.push(("triggers/pr-opened.toml", opened));

    let outcome = check(&factory("pull-request-on", &files));

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
}

#[test]
fn a_pull_request_trigger_rejects_other_events_and_keys() {
    let trigger = "source = \"github\"\nrepo = \"owner/repo\"\non = \"pull_request.closed\"\nworkflow = \"implement\"\n";
    let keyed = TRIGGER.replace("issues.labeled", "pull_request.labeled");
    let mut files = with("triggers/agent-label.toml", trigger);
    files.push(("triggers/keyed.toml", &keyed));

    let outcome = check(&factory("pull-request-closed", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:3: a GitHub trigger handles `issues.labeled`, `issues.opened`, `pull_request.labeled`, `pull_request.opened`, `pull_request.comment`, `pull_request_review_comment`, `pull_request_review.submitted` or `pull_request.review_requested`, not `pull_request.closed`\n\
         triggers/keyed.toml:7: a GitHub trigger's `key` is `pull_request.number`\n"
    );
}

#[test]
fn a_step_timeout_must_be_a_duration_in_seconds_minutes_or_hours() {
    let ok = workflow_with(
        "timeout-ok",
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\ntimeout = \"45m\"\n",
    );
    let bad = workflow_with(
        "timeout-bad",
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\ntimeout = \"soon\"\n",
    );

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(bad.code, 1);
    assert!(
        bad.stderr
            .contains("\"soon\" is not a duration such as 90s, 15m or 2h"),
        "{}",
        bad.stderr
    );
}

#[test]
fn a_step_timeout_too_large_to_count_is_refused() {
    let bad = workflow_with(
        "timeout-huge",
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\ntimeout = \"18446744073709551615h\"\n",
    );

    assert_eq!(bad.code, 1);
    assert!(
        bad.stderr.contains("is not a duration such as"),
        "{}",
        bad.stderr
    );
}

const SCHEDULE: &str = r#"source = "schedule"
repo = "owner/repo"
at = "09:00"
days = ["mon", "tue", "wed", "thu", "fri"]
every = "1h"
until = "18:00"
timezone = "Europe/Paris"
key = "support-day"
prompt = "Sweep the support queue."
workflow = "implement"
"#;

fn schedule(name: &str, trigger: &str) -> Outcome {
    let mut files = valid();
    files.push(("triggers/support-day.toml", trigger));
    check(&factory(name, &files))
}

#[test]
fn a_schedule_trigger_passes() {
    let outcome = schedule("schedule-valid", SCHEDULE);

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn a_bad_schedule_field_names_its_line() {
    let cases = [
        (
            "at = \"09:00\"",
            "at = \"9am\"",
            "triggers/support-day.toml:3:6: \"9am\" is not a time of day such as \"09:00\"\n",
        ),
        (
            "\"fri\"]",
            "\"fry\"]",
            "triggers/support-day.toml:4:8: \"fry\" is not a day: use mon, tue, wed, thu, fri, sat or sun\n",
        ),
        (
            "every = \"1h\"",
            "every = \"hourly\"",
            "triggers/support-day.toml:5:9: \"hourly\" is not a duration such as 90s, 15m or 2h\n",
        ),
        (
            "until = \"18:00\"",
            "until = \"evening\"",
            "triggers/support-day.toml:6:9: \"evening\" is not a time of day such as \"18:00\" or a duration such as 8h\n",
        ),
        (
            "Europe/Paris",
            "Europe/Atlantis",
            "triggers/support-day.toml:7:12: \"Europe/Atlantis\" is not a time zone such as \"Europe/Paris\"\n",
        ),
        (
            "until = \"18:00\"",
            "until = \"08:00\"",
            "triggers/support-day.toml:6: `until` is before `at`, so it never fires\n",
        ),
        (
            "at = \"09:00\"\n",
            "",
            "triggers/support-day.toml:1: a schedule trigger needs `at = \"HH:MM\"`\n",
        ),
        (
            "repo = \"owner/repo\"\n",
            "",
            "triggers/support-day.toml:1: a schedule trigger needs `repo = \"owner/name\"`\n",
        ),
    ];
    for (index, (from, to, error)) in cases.into_iter().enumerate() {
        let outcome = schedule(
            &format!("schedule-bad-{index}"),
            &SCHEDULE.replace(from, to),
        );

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, error),
            "{to:?}"
        );
    }
}

#[test]
fn only_a_schedule_trigger_has_schedule_fields() {
    let trigger = format!("{TRIGGER}at = \"09:00\"\nprompt = \"Sweep.\"\n");

    let outcome = check(&factory(
        "schedule-fields-on-github",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:8: only a schedule trigger has `at`\n\
             triggers/agent-label.toml:9: only a schedule trigger has `prompt`\n"
        )
    );
}

#[test]
fn a_schedule_repeats_at_most_once_a_minute() {
    let outcome = schedule(
        "schedule-every-seconds",
        &SCHEDULE.replace("every = \"1h\"", "every = \"30s\""),
    );

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "triggers/support-day.toml:5: `every` is shorter than the intake's 1-minute poll\n"
        )
    );
}

#[test]
fn a_schedule_waits_at_least_five_polls_before_it_skips_a_late_firing() {
    for late in ["10s", "2m", "299s"] {
        let outcome = schedule(
            &format!("schedule-late-{late}"),
            &format!("{SCHEDULE}late = \"{late}\"\n"),
        );

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (
                1,
                "triggers/support-day.toml:11: `late` is under 5 minutes, so a firing the intake sees a poll late is skipped\n"
            ),
            "{late}"
        );
    }
    let outcome = schedule("schedule-late-5m", &format!("{SCHEDULE}late = \"5m\"\n"));
    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn only_a_schedule_trigger_has_late() {
    let linear =
        "source = \"linear\"\non = \"issue.created\"\nworkflow = \"implement\"\nlate = \"3h\"\n";

    let outcome = check(&factory(
        "late-on-linear",
        &with("triggers/agent-label.toml", linear),
    ));

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:4: only a schedule trigger has `late`\n"
        )
    );
}

#[test]
fn a_github_trigger_without_on_names_its_source_line() {
    let trigger = TRIGGER.replace("on = \"issues.labeled\"\n", "");

    let outcome = check(&factory(
        "github-no-on",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome
            .stderr
            .starts_with("triggers/agent-label.toml:2: a GitHub trigger handles"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_negative_or_infinite_price_names_its_file_and_line() {
    for (name, rate) in [("negative-price", "-1.0"), ("infinite-price", "inf")] {
        let prices = format!(
            "[\"claude-opus-5-5\"]\ninput = 5.0\noutput = {rate}\ncache_read = 0.5\ncache_write = 6.25\n"
        );

        let outcome = check(&factory(name, &with("prices.toml", &prices)));

        assert_eq!(outcome.code, 1, "{name}");
        assert!(
            outcome.stderr.starts_with("prices.toml:3:")
                && outcome
                    .stderr
                    .contains("dollars per million tokens, zero or more"),
            "{}",
            outcome.stderr
        );
    }
}

#[test]
fn a_factory_with_lanes_passes() {
    let outcome = check(&factory("lanes-ok", &with("lanes.toml", LANES)));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn a_lane_that_is_not_team_slash_theme_fails_with_its_line() {
    let lanes = LANES.replace("\"3D/mobile\"", "\"mobile\"");

    let outcome = check(&factory("lanes-bad", &with("lanes.toml", &lanes)));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "lanes.toml:3: lane `mobile` is not `<team>/<theme>`\n"
    );
}

#[test]
fn a_malformed_fallback_and_trigger_lane_fail_with_their_lines() {
    let trigger = format!("{TRIGGER}lane = \"mobile\"\n");
    let mut files = with("lanes.toml", "fallback = \"misc\"\n");
    files.retain(|(path, _)| *path != "triggers/agent-label.toml");
    files.push(("triggers/agent-label.toml", &trigger));

    let outcome = check(&factory("lanes-fallback", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:8: lane `mobile` is not `<team>/<theme>`\n\
         lanes.toml:1: lane `misc` is not `<team>/<theme>`\n"
    );
}

#[test]
fn a_lane_rule_with_an_unknown_field_fails_with_its_line() {
    let lanes = LANES.replace("branch =", "owner =");

    let outcome = check(&factory("lanes-field", &with("lanes.toml", &lanes)));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.starts_with("lanes.toml:8:")
            && outcome.stderr.contains("unknown field `owner`"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_lane_rule_that_matches_on_nothing_fails_with_its_line() {
    let lanes = "[[rules]]\nlane = \"3D/mobile\"\n";

    let outcome = check(&factory("lanes-bare", &with("lanes.toml", lanes)));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "lanes.toml:1: a rule needs `key`, `team`, `project` or `branch`\n"
    );
}

#[test]
fn lanes_in_yaml_are_read_too() {
    let lanes = "rules:\n  - key: 3D-600\n    lane: mobile\n";

    let outcome = check(&factory("lanes-yaml", &with("lanes.yaml", lanes)));

    assert_eq!(
        outcome.stderr,
        "lanes.yaml:2: lane `mobile` is not `<team>/<theme>`\n"
    );
}

#[test]
fn a_lane_with_a_newline_fails_check() {
    let lanes = "fallback = \"OPS/chores\\nforged\"\n";

    let outcome = check(&factory("lanes-newline", &with("lanes.toml", lanes)));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.contains("is not `<team>/<theme>`"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_linear_trigger_uses_a_supported_event_filter_and_key() {
    let view = "source = \"linear.view\"\nview = \"6b3c2f9a1d4e\"\non = \"issue.entered\"\nworkflow = \"implement\"\nkey = \"issue.identifier\"\nbackfill = true\n";
    let issues = "source = \"linear\"\non = \"comment.created\"\nfilter = { team = \"ENG\", label = \"agent\" }\nworkflow = \"implement\"\n";
    let wrong = "source = \"linear\"\non = \"issue.entered\"\nfilter = { priority = \"x\" }\nworkflow = \"implement\"\nkey = \"issue.id\"\n";
    let mut files = with("triggers/agent-label.toml", view);
    files.push(("triggers/comments.toml", issues));
    files.push(("triggers/wrong.toml", wrong));

    let outcome = check(&factory("linear-triggers", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/wrong.toml:2: a `linear` trigger handles `issue.created`, `issue.state_changed`, `comment.created`, not `issue.entered`\n\
         triggers/wrong.toml:3: a `linear` trigger filters on `team`, `project`, `label` or `state`\n\
         triggers/wrong.toml:5: a Linear trigger's `key` is `issue.identifier`\n"
    );
}

#[test]
fn a_linear_project_trigger_names_its_project_event_and_filter() {
    let trigger =
        |rest: &str| format!("source = \"linear.project\"\nworkflow = \"implement\"\n{rest}");
    let good = trigger(
        "project = \"3f0c9a52-6d1b-4e8f-a7c4-b1d2e3f40516\"\non = \"issue.entered\"\nbackfill = true\nfilter = { assignee = \"ada@example.com\", state = [\"triage\", \"backlog\"] }\n",
    );
    let one =
        trigger("project = \"a1b2c3\"\non = \"issue.left\"\nfilter = { state = \"started\" }\n");
    let mut files = with("triggers/agent-label.toml", &good);
    files.push(("triggers/one.toml", &one));
    let ok = check(&factory("linear-project", &files));
    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));

    let project = "a `linear.project` trigger names a `project`: its UUID or its slug id";
    let assignee = "filter `assignee` is a Linear user's id or email";
    let states = "filter `state` lists state types: `triage`, `backlog`, `unstarted`, `started`, `completed`, `canceled`, `duplicate`";
    for (index, (rest, expected)) in [
        ("on = \"issue.entered\"\n", project),
        ("project = \"a:b\"\non = \"issue.entered\"\n", project),
        (
            "project = \"p\"\non = \"issue.created\"\n",
            "a `linear.project` trigger handles `issue.entered`, `issue.left`, not `issue.created`",
        ),
        (
            "project = \"p\"\non = \"issue.left\"\nfilter = { label = \"x\" }\n",
            "a `linear.project` trigger filters on `assignee` or `state`",
        ),
        (
            "project = \"p\"\non = \"issue.left\"\nfilter = { assignee = \"\" }\n",
            assignee,
        ),
        (
            "project = \"p\"\non = \"issue.left\"\nfilter = { assignee = \"ada\" }\n",
            assignee,
        ),
        (
            "project = \"p\"\non = \"issue.left\"\nfilter = { assignee = [\"a@b.c\"] }\n",
            "filter `assignee` is a string, not a list",
        ),
        (
            "project = \"p\"\non = \"issue.left\"\nfilter = { state = [] }\n",
            states,
        ),
        (
            "project = \"p\"\non = \"issue.left\"\nfilter = { state = [\"Todo\"] }\n",
            states,
        ),
        (
            "project = \"p\"\non = \"issue.left\"\nfilter = { state = 3 }\n",
            "expected a string or a list of strings",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let bad = trigger(rest);
        let files = with("triggers/agent-label.toml", &bad);
        let outcome = check(&factory(&format!("linear-project-{index}"), &files));
        assert_eq!(outcome.code, 1, "{rest}");
        assert!(
            outcome.stderr.contains(expected),
            "{rest}: {}",
            outcome.stderr
        );
    }

    let list = "source = \"linear\"\non = \"issue.created\"\nproject = \"p\"\nfilter = { state = [\"Todo\"] }\nworkflow = \"implement\"\n";
    let outcome = check(&factory(
        "linear-list",
        &with("triggers/agent-label.toml", list),
    ));
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:3: only a `linear.project` trigger names a `project`\n\
         triggers/agent-label.toml:4: filter `state` is a string, not a list\n"
    );
}

#[test]
fn a_linear_or_slack_trigger_may_name_the_repo_its_tasks_work_in() {
    let linear = "source = \"linear\"\nrepo = \"owner/repo\"\non = \"issue.created\"\nworkflow = \"implement\"\n";
    let slack = "source = \"slack\"\nchannel = \"C0123\"\nrepo = \"owner/repo\"\non = \"message.posted\"\nworkflow = \"implement\"\n";
    let bare = "source = \"linear.view\"\nview = \"6b3c2f9a1d4e\"\nrepo = \"repo\"\non = \"issue.entered\"\nworkflow = \"implement\"\n";
    let mut files = with("triggers/agent-label.toml", linear);
    files.push(("triggers/slack.toml", slack));
    let ok = check(&factory("linear-slack-repo", &files));
    files.push(("triggers/bare.toml", bare));
    let bad = check(&factory("linear-bare-repo", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (bad.code, bad.stderr.as_str()),
        (
            1,
            "triggers/bare.toml:3: a Linear trigger's `repo` is `owner/name`\n"
        )
    );
}

#[test]
fn a_slack_trigger_names_its_channel_and_filters_on_text_only() {
    let good = "source = \"slack\"\nchannel = \"C0123\"\non = \"message.posted\"\nfilter = { text = \"deploy\" }\nworkflow = \"implement\"\nbackfill = true\n";
    let wrong = "source = \"slack\"\non = \"message\"\nfilter = { user = \"U1\" }\nworkflow = \"implement\"\nkey = \"ts\"\n";
    let stray = "source = \"linear\"\nchannel = \"C0123\"\non = \"comment.created\"\nworkflow = \"implement\"\n";
    let mut files = with("triggers/agent-label.toml", good);
    files.push(("triggers/wrong.toml", wrong));
    files.push(("triggers/stray.toml", stray));

    let outcome = check(&factory("slack-triggers", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/stray.toml:2: only a Slack trigger names a `channel`\n\
         triggers/wrong.toml:2: a Slack trigger handles `message.posted`, not `message`\n\
         triggers/wrong.toml:1: a Slack trigger needs `channel = \"<channel id>\"`\n\
         triggers/wrong.toml:3: a Slack trigger filters on `text` only\n\
         triggers/wrong.toml:5: a Slack trigger's `key` is `message.ts`\n"
    );
}

#[test]
fn a_comment_trigger_filters_on_the_pull_request_s_author() {
    let good = "source = \"github\"\nrepo = \"owner/name\"\non = \"pull_request_review.submitted\"\nfilter = { author = \"sam\", commenter = \"acme-bot\" }\nworkflow = \"implement\"\n";
    let bare = "source = \"github\"\nrepo = \"owner/name\"\non = \"pull_request.comment\"\nworkflow = \"implement\"\n";
    let label = "source = \"github\"\nrepo = \"owner/name\"\non = \"pull_request_review_comment\"\nfilter = { author = \"sam\", label = \"x\" }\nworkflow = \"implement\"\n";
    let mut files = with("triggers/agent-label.toml", good);
    files.push(("triggers/bare.toml", bare));
    files.push(("triggers/label.toml", label));

    let outcome = check(&factory("comment-triggers", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/bare.toml:3: a `pull_request.comment` trigger needs `filter = { author = \"<GitHub login>\" }`, and takes `commenter` too\n\
         triggers/label.toml:4: a `pull_request_review_comment` trigger needs `filter = { author = \"<GitHub login>\" }`, and takes `commenter` too\n"
    );
}

#[test]
fn comment_and_review_triggers_load_in_a_factory_of_several_runners() {
    let trigger = |on: &str| {
        format!(
            "source = \"github\"\nrepo = \"owner/name\"\non = \"{on}\"\nfilter = {{ author = \"sam\" }}\nworkflow = \"implement\"\n"
        )
    };
    let (comment, thread, review) = (
        trigger("pull_request.comment"),
        trigger("pull_request_review_comment"),
        trigger("pull_request_review.submitted"),
    );
    let mut files = with("triggers/agent-label.toml", &comment);
    files.push(("triggers/thread.toml", &thread));
    files.push(("triggers/review.toml", &review));
    // `valid()` already holds one runner.
    files.push(("runners/two.toml", RUNNER));

    let outcome = check(&factory("comment-runners", &files));

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn a_review_request_trigger_names_a_reviewer_and_no_repository() {
    let good = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"octo-cat\"\nworkflow = \"implement\"\n";
    let wrong = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"sam:x\"\nrepo = \"owner/name\"\nworkflow = \"implement\"\nkey = \"pull_request.number\"\n";
    let stray = "source = \"github\"\nrepo = \"owner/name\"\non = \"issues.opened\"\nreviewer = \"sam\"\nworkflow = \"implement\"\n";
    let mut files = with("triggers/agent-label.toml", good);
    files.push(("triggers/wrong.toml", wrong));
    files.push(("triggers/stray.toml", stray));

    let outcome = check(&factory("review-triggers", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/stray.toml:4: only a GitHub `pull_request.review_requested` trigger names a `reviewer`\n\
         triggers/wrong.toml:3: a `pull_request.review_requested` trigger needs `reviewer = \"<GitHub login>\"`\n\
         triggers/wrong.toml:4: a `pull_request.review_requested` trigger takes no `repo`: its tasks work in the pull request's repository, keyed by it and the reviewer; list repositories in `repos` to start tasks only there\n\
         triggers/wrong.toml:6: a `pull_request.review_requested` trigger takes no `key`: its tasks work in the pull request's repository, keyed by it and the reviewer\n"
    );
}

#[test]
fn a_review_request_trigger_names_its_teams_as_org_slash_team() {
    let good = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"octo-cat\"\nteams = [\"acme/core_team\", \"acme/web-1\"]\nworkflow = \"implement\"\n";
    let wrong = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"sam\"\nteams = [\"core\", \"acme/a+b\"]\nworkflow = \"implement\"\n";
    let stray = "source = \"github\"\nrepo = \"owner/name\"\non = \"issues.opened\"\nteams = [\"acme/core\"]\nworkflow = \"implement\"\n";
    let mut files = with("triggers/agent-label.toml", good);
    files.push(("triggers/wrong.toml", wrong));
    let empty = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"sam\"\nteams = []\nworkflow = \"implement\"\n";
    files.push(("triggers/stray.toml", stray));
    files.push(("triggers/empty.toml", empty));

    let outcome = check(&factory("review-teams", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/empty.toml:4: `teams` is empty: list an `org/team`, or leave `teams` out for the reviewer's own requests\n\
         triggers/stray.toml:4: only a GitHub `pull_request.review_requested` trigger names `teams`\n\
         triggers/wrong.toml:4: team `core` is not `org/team`, a GitHub organization and team slug\n\
         triggers/wrong.toml:4: team `acme/a+b` is not `org/team`, a GitHub organization and team slug\n"
    );
}

#[test]
fn check_passes_a_debounce_and_refuses_a_bad_one_with_its_line() {
    let schedule =
        "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"09:00\"\nworkflow = \"implement\"\n";
    let cases = [
        (
            "debounce-valid",
            TRIGGER,
            "key = \"{repo}#{issue}\"\nquiet = \"5m\"\nedges = \"trailing\"\nmax_wait = \"2h\"\n",
            "",
        ),
        (
            "debounce-short-max-wait",
            TRIGGER,
            "quiet = \"30m\"\nmax_wait = \"10m\"\n",
            "triggers/agent-label.toml:9: `debounce.max_wait` is 600s, shorter than its `quiet` of 1800s\n",
        ),
        (
            "debounce-long-max-wait",
            TRIGGER,
            "max_wait = \"8d\"\n",
            "triggers/agent-label.toml:9: `debounce.max_wait` is 691200s: the intake reads back a group at most 7 days\n",
        ),
        (
            "debounce-schedule",
            schedule,
            "quiet = \"5m\"\n",
            "triggers/agent-label.toml:6: a schedule or `priory request` has no burst to fold, so it takes no `debounce`\n",
        ),
        (
            "debounce-brace",
            TRIGGER,
            "key = \"{channel:{thread}\"\n",
            "triggers/agent-label.toml:10:7: \"{channel:{thread}\": \"channel:{thread\" is not a field path such as `name` or `alarm.name`\n",
        ),
        (
            "debounce-edges",
            TRIGGER,
            "edges = \"middle\"\n",
            "triggers/agent-label.toml:10:9: unknown variant `middle`, expected one of `leading`, `trailing`, `both`\n",
        ),
    ];
    for (name, trigger, debounce, expected) in cases {
        let trigger = format!("{trigger}\n[debounce]\n{debounce}");
        let outcome = check(&factory(name, &with("triggers/agent-label.toml", &trigger)));

        assert_eq!(outcome.stderr, expected, "{name}");
        assert_eq!(outcome.code, i32::from(!expected.is_empty()), "{name}");
    }
}

#[test]
fn a_review_request_trigger_needs_a_token_when_the_intake_has_only_github_tokens() {
    let settings = "name = \"demo\"\n\n[intake]\nhost = \"diocese-elsewhere\"\ngithub_tokens = { acme = \"GH_TOKEN_ACME\", Sam = \"GH_TOKEN_SAM\" }\n";
    let review = |reviewer: &str, owner: &str| {
        format!(
            "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"{reviewer}\"\n{owner}workflow = \"implement\"\n"
        )
    };
    let own = review("sam", "");
    let named = review("octocat", "owner = \"ACME\"\n");
    let unresolved = review("kim", "");
    let unknown = review("lee", "owner = \"nobody\"\n");
    let first = review("pat", "owner = \"acme\"\n");
    let second = review("pat", "owner = \"sam\"\n");
    let stray = "source = \"github\"\nrepo = \"owner/name\"\non = \"issues.opened\"\nowner = \"acme\"\nworkflow = \"implement\"\n";
    let mut files = with("factory.toml", settings);
    files.retain(|(path, _)| *path != "triggers/agent-label.toml");
    files.extend([
        ("triggers/own.toml", own.as_str()),
        ("triggers/named.toml", named.as_str()),
        ("triggers/unresolved.toml", unresolved.as_str()),
        ("triggers/unknown.toml", unknown.as_str()),
        ("triggers/pat-a.toml", first.as_str()),
        ("triggers/pat-b.toml", second.as_str()),
        ("triggers/stray.toml", stray),
    ]);

    let outcome = check(&factory("review-tokens", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/pat-b.toml:4: `owner` is `sam`, but the trigger `pat-a` searches `pat`'s review requests with the token of `acme`: one search reads each reviewer's requests\n\
         triggers/unknown.toml:4: `owner` is `nobody`, which `[intake] github_tokens` does not name\n\
         triggers/unresolved.toml:3: `[intake] github_tokens` has no entry for `kim`: add one, or set `owner` to the entry whose token searches `kim`'s review requests\n\
         triggers/stray.toml:4: only a GitHub `pull_request.review_requested` trigger names an `owner`\n"
    );
}

#[test]
fn a_trigger_takes_closed_issues_run_and_no_other_value() {
    let linear = |value: &str| {
        format!(
            "source = \"linear\"\non = \"issue.created\"\nclosed_issues = \"{value}\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\n"
        )
    };
    for (value, code, stderr) in [
        ("run", 0, ""),
        (
            "settle",
            1,
            "triggers/agent-label.toml:3:17: unknown variant `settle`, expected `run`\n",
        ),
    ] {
        let outcome = check(&factory(
            &format!("closed-issues-{value}"),
            &with("triggers/agent-label.toml", &linear(value)),
        ));

        assert_eq!(outcome.stderr, stderr, "{value}");
        assert_eq!(outcome.code, code, "{value}");
    }
}

#[test]
fn a_review_request_trigger_names_its_repos_as_owner_slash_name() {
    let review = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"sam\"\nworkflow = \"implement\"\n";
    let good = format!("{review}repos = [\"acme/widgets\", \"Acme/Tools\"]\n");
    let wrong = format!("{review}repos = [\"widgets\", \"a/b/c\"]\n");
    let empty = format!("{review}repos = []\n");
    let stray = "source = \"github\"\nrepo = \"owner/name\"\non = \"issues.opened\"\nrepos = [\"acme/widgets\"]\nworkflow = \"implement\"\n";
    let mut files = with("triggers/agent-label.toml", &good);
    files.push(("triggers/wrong.toml", &wrong));
    files.push(("triggers/empty.toml", &empty));
    files.push(("triggers/stray.toml", stray));

    let outcome = check(&factory("review-repos", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/empty.toml:5: `repos` is empty, so the trigger starts no task: list an `owner/name`, or leave `repos` out for every repository\n\
         triggers/stray.toml:4: only a GitHub `pull_request.review_requested` trigger names `repos`\n\
         triggers/wrong.toml:5: `repos` names `widgets`: a GitHub `owner/name`\n\
         triggers/wrong.toml:5: `repos` names `a/b/c`: a GitHub `owner/name`\n"
    );
}
