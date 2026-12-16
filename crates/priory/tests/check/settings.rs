use super::*;

#[test]
fn a_trigger_or_workflow_naming_an_unknown_band_names_its_line() {
    let trigger = format!("{TRIGGER}band = \"someday\"\n");
    let workflow = WORKFLOW.replacen(
        "start = \"implement\"\n",
        "start = \"implement\"\nband = \"urgent\"\n",
        1,
    );
    let mut files = with("triggers/agent-label.toml", &trigger);
    files.retain(|(file, _)| *file != "workflows/implement.toml");
    files.push(("workflows/implement.toml", &workflow));

    let outcome = check(&factory("unknown-band", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:8: band `someday` is not one of blocker, now, today, later\n\
         workflows/implement.toml:3: band `urgent` is not one of blocker, now, today, later\n"
    );
}

#[test]
fn a_workflow_naming_an_unknown_wake_band_names_its_line() {
    let workflow = WORKFLOW.replacen(
        "start = \"implement\"\n",
        "start = \"implement\"\nwake_band = \"urgent\"\n",
        1,
    );
    let files = with("workflows/implement.toml", &workflow);

    let outcome = check(&factory("unknown-wake-band", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:3: wake_band `urgent` is not one of blocker, now, today, later\n"
    );
}

#[test]
fn factory_toml_renames_the_bands() {
    let trigger = format!("{TRIGGER}band = \"p1\"\n");
    let mut files = with("triggers/agent-label.toml", &trigger);
    files.retain(|(file, _)| *file != "factory.toml");
    files.push((
        "factory.toml",
        "name = \"demo\"\nbands = [\"p0\", \"p1\"]\n",
    ));
    let ok = check(&factory("renamed-bands", &files));
    files.retain(|(file, _)| *file != "factory.toml");
    files.push((
        "factory.toml",
        "name = \"demo\"\nbands = [\"p0\", \"p0\"]\n",
    ));
    let duplicate = check(&factory("duplicate-bands", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(duplicate.code, 1);
    assert_eq!(
        duplicate.stderr,
        "factory.toml:2: `bands` needs at least one band, each named once\n\
         triggers/agent-label.toml:8: band `p1` is not one of p0, p0\n"
    );
}

#[test]
fn preempt_names_bands_the_factory_has_above_its_last() {
    let good = "name = \"demo\"\n\n[queue]\npreempt = [\"blocker\"]\n";
    let ok = check(&factory("preempt-ok", &with("factory.toml", good)));
    let unknown = good.replace("[\"blocker\"]", "[\"urgent\"]");
    let unknown = check(&factory("preempt-unknown", &with("factory.toml", &unknown)));
    let last = good.replace("[\"blocker\"]", "[\"blocker\", \"later\"]");
    let last = check(&factory("preempt-last", &with("factory.toml", &last)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(unknown.code, 1);
    assert_eq!(
        unknown.stderr,
        "factory.toml:3: `preempt` names band `urgent`, which is not one of blocker, now, today, later\n"
    );
    assert_eq!(last.code, 1);
    assert_eq!(
        last.stderr,
        "factory.toml:3: `preempt` names band `later`, the last band, which has no band below it\n"
    );
}

#[test]
fn queue_age_takes_a_duration() {
    let good = "name = \"demo\"\n\n[queue]\nage = \"24h\"\n";
    let ok = check(&factory("age-ok", &with("factory.toml", good)));
    let day = good.replace("\"24h\"", "\"1 day\"");
    let day = check(&factory("age-day", &with("factory.toml", &day)));
    let zero = good.replace("\"24h\"", "\"0h\"");
    let zero = check(&factory("age-zero", &with("factory.toml", &zero)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(day.code, 1);
    assert!(
        day.stderr
            .starts_with("factory.toml:4:7: \"1 day\" is not a duration such as 90s, 15m or 2h"),
        "{}",
        day.stderr
    );
    assert_eq!(zero.code, 1);
    assert!(
        zero.stderr.contains("\"0h\" is not a duration such as"),
        "{}",
        zero.stderr
    );
}

#[test]
fn a_jam_agent_must_exist() {
    let good = "name = \"demo\"\n\n[queue]\njam_after = \"45m\"\njam_agent = \"implementer\"\n";
    let ok = check(&factory("jam-ok", &with("factory.toml", good)));
    let unknown = good.replace("\"implementer\"", "\"unblocker\"");
    let unknown = check(&factory("jam-agent", &with("factory.toml", &unknown)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (unknown.code, unknown.stderr.as_str()),
        (
            1,
            "factory.toml:3: the jam agent `unblocker` does not exist\n"
        )
    );
}

#[test]
fn overlap_ignore_takes_path_globs() {
    let good =
        "name = \"demo\"\n\n[queue]\noverlap_ignore = [\"pnpm-lock.yaml\", \"**/Cargo.lock\"]\n";
    let ok = check(&factory("overlap-ignore-ok", &with("factory.toml", good)));
    let bad = good.replace("\"**/Cargo.lock\"", "\"[ab]\"");
    let bad = check(&factory("overlap-ignore-bad", &with("factory.toml", &bad)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(bad.code, 1);
    assert_eq!(
        bad.stderr,
        "factory.toml:3: in `overlap_ignore`, the path glob `[ab]` holds `[`: a glob takes *, **, ? and {a,b}\n"
    );
}

fn check_overlap_ignore(name: &str, glob: &str) -> Outcome {
    let toml = format!("name = \"demo\"\n\n[queue]\noverlap_ignore = [\"{glob}\"]\n");
    check(&factory(name, &with("factory.toml", &toml)))
}

fn assert_refused_as_every_file(name: &str, glob: &str) {
    let outcome = check_overlap_ignore(name, glob);

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        format!(
            "factory.toml:3: in `overlap_ignore`, the path glob `{glob}` matches every file, \
which would turn the overlap hold off: set `overlap = false` instead\n"
        )
    );
}

#[test]
fn overlap_ignore_refuses_a_double_star() {
    assert_refused_as_every_file("overlap-ignore-all-double-star", "**");
}

#[test]
fn overlap_ignore_refuses_a_double_star_then_star() {
    assert_refused_as_every_file("overlap-ignore-all-double-star-star", "**/*");
}

#[test]
fn overlap_ignore_refuses_two_double_stars() {
    assert_refused_as_every_file("overlap-ignore-all-two-double-stars", "**/**");
}

#[test]
fn overlap_ignore_refuses_globs_that_together_match_every_file() {
    let toml = "name = \"demo\"\n\n[queue]\noverlap_ignore = [\"*\", \"*/**\"]\n";
    let outcome = check(&factory(
        "overlap-ignore-all-pair",
        &with("factory.toml", toml),
    ));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        "factory.toml:3: in `overlap_ignore`, the path globs together match every file, which \
would turn the overlap hold off: set `overlap = false` instead\n"
    );
}

#[test]
fn overlap_ignore_keeps_a_star_for_root_files_and_a_lockfile_glob() {
    let star = check_overlap_ignore("overlap-ignore-root-star", "*");
    let lock = check_overlap_ignore("overlap-ignore-lockfile", "**/Cargo.lock");

    assert_eq!((star.code, star.stderr.as_str()), (0, ""));
    assert_eq!((lock.code, lock.stderr.as_str()), (0, ""));
}

#[test]
fn review_limit_takes_a_positive_number() {
    let good = "name = \"demo\"\n\n[queue]\nreview_limit = 5\n";
    let ok = check(&factory("review-limit-ok", &with("factory.toml", good)));
    let zero = good.replace("= 5", "= 0");
    let zero = check(&factory("review-limit-zero", &with("factory.toml", &zero)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(zero.code, 1);
    assert_eq!(
        zero.stderr,
        "factory.toml:4:16: invalid value: integer `0`, expected a nonzero u32\n"
    );
}

#[test]
fn a_lanes_review_limit_and_a_batch_rollout_take_a_positive_number() {
    let lanes = format!("{LANES}\n[lane.\"3D/mobile\"]\nreview_limit = 2\n");
    let batch = "name = \"demo\"\n\n[batch]\nworkflow = \"implement\"\nrollout = 3\n";
    let mut files = with("factory.toml", batch);
    files.push(("lanes.toml", &lanes));
    let ok = check(&factory("lane-review-ok", &files));
    let lanes_zero = lanes.replace("review_limit = 2", "review_limit = 0");
    let lane_zero = check(&factory(
        "lane-review-zero",
        &with("lanes.toml", &lanes_zero),
    ));
    let batch_zero = batch.replace("rollout = 3", "rollout = 0");
    let rollout_zero = check(&factory("rollout-zero", &with("factory.toml", &batch_zero)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(lane_zero.code, 1);
    assert!(
        lane_zero
            .stderr
            .ends_with(": invalid value: integer `0`, expected a nonzero u32\n"),
        "{}",
        lane_zero.stderr
    );
    assert_eq!(
        (rollout_zero.code, rollout_zero.stderr.as_str()),
        (
            1,
            "factory.toml:5:11: invalid value: integer `0`, expected a nonzero u32\n"
        )
    );
}

#[test]
fn fair_lanes_and_max_running_pass_and_a_bad_one_names_its_line() {
    let settings = "name = \"demo\"\n\n[queue]\nfair = \"lane\"\n";
    let lanes = format!("{LANES}\n[lane.\"3D/mobile\"]\nmax_running = 2\nweight = 3\n");
    let trigger = format!("{TRIGGER}max_running = 3\n");
    let files = |settings: &str, lanes: &str, trigger: &str| -> Vec<(String, String)> {
        let mut files: Vec<_> = valid()
            .into_iter()
            .filter(|(file, _)| !["factory.toml", "triggers/agent-label.toml"].contains(file))
            .map(|(file, content)| (file.to_owned(), content.to_owned()))
            .collect();
        files.push(("factory.toml".into(), settings.into()));
        files.push(("lanes.toml".into(), lanes.into()));
        files.push(("triggers/agent-label.toml".into(), trigger.into()));
        files
    };
    let run = |name: &str, files: Vec<(String, String)>| {
        let files: Vec<_> = files
            .iter()
            .map(|(file, content)| (file.as_str(), content.as_str()))
            .collect();
        check(&factory(name, &files))
    };

    let ok = run("fair-ok", files(settings, &lanes, &trigger));
    let by_trigger = run(
        "fair-trigger",
        files(
            &settings.replace("\"lane\"", "\"trigger\""),
            &lanes,
            &trigger,
        ),
    );
    let unknown = run(
        "fair-unknown",
        files(&settings.replace("\"lane\"", "\"team\""), &lanes, &trigger),
    );
    let no_weight = run(
        "weight-zero",
        files(
            settings,
            &lanes.replace("weight = 3", "weight = 0"),
            &trigger,
        ),
    );
    let heaviest = run(
        "weight-ten",
        files(
            settings,
            &lanes.replace("weight = 3", "weight = 10"),
            &trigger,
        ),
    );
    let too_heavy = run(
        "weight-eleven",
        files(
            settings,
            &lanes.replace("weight = 3", "weight = 11"),
            &trigger,
        ),
    );
    let zero = run(
        "max-running-zero",
        files(settings, &lanes, &trigger.replace("= 3", "= 0")),
    );
    let bad_lane = run(
        "max-running-lane",
        files(
            settings,
            &lanes.replace("\"3D/mobile\"]", "\"mobile\"]"),
            &trigger,
        ),
    );

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!((by_trigger.code, by_trigger.stderr.as_str()), (0, ""));
    assert_eq!(unknown.code, 1);
    assert!(
        unknown.stderr.starts_with("factory.toml:4:")
            && unknown
                .stderr
                .contains("unknown variant `team`, expected `lane` or `trigger`"),
        "{}",
        unknown.stderr
    );
    assert_eq!(no_weight.code, 1);
    assert!(
        no_weight.stderr.starts_with("lanes.toml:")
            && no_weight
                .stderr
                .contains("`weight` is 0: give at least 1, or hold the lane's tasks instead"),
        "{}",
        no_weight.stderr
    );
    assert_eq!((heaviest.code, heaviest.stderr.as_str()), (0, ""));
    assert_eq!(too_heavy.code, 1);
    assert!(
        too_heavy.stderr.starts_with("lanes.toml:")
            && too_heavy.stderr.contains(
                "`weight` is 11: give at most 10, or move the other lanes' tasks to a lower band"
            ),
        "{}",
        too_heavy.stderr
    );
    assert_eq!(zero.code, 1);
    assert!(
        zero.stderr.starts_with("triggers/agent-label.toml:8:")
            && zero
                .stderr
                .contains("`max_running` is 0: give at least 1, or hold the tasks instead"),
        "{}",
        zero.stderr
    );
    assert_eq!(bad_lane.code, 1);
    assert_eq!(
        bad_lane.stderr,
        "lanes.toml:11: `[lane]` `mobile` is not a lane such as `team/theme`\n"
    );
}

#[test]
fn a_lane_window_passes_and_each_bad_one_is_refused() {
    let good = "[lane.\"OSS/priory\"]\nmax_running = 2\nmax_running_outside = 6\nwhen = { days = [\"mon\", \"fri\"], hours = \"08:00-18:00\" }\n";
    let ok = check(&factory("window-ok", &with("lanes.toml", good)));
    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));

    let incomplete = "`[lane]` `OSS/priory` needs `max_running` beside `when`, and `when` beside `max_running_outside`";
    for (name, from, to, message) in [
        ("window-no-cap", "max_running = 2\n", "", incomplete),
        ("window-no-when", "when = {", "#", incomplete),
        (
            "window-hours",
            "08:00-18:00",
            "8 to 6",
            "\"8 to 6\" is not hours such as \"08:00-18:00\"",
        ),
        (
            "window-zero",
            "outside = 6",
            "outside = 0",
            "`max_running` is 0: give at least 1",
        ),
        (
            "window-day",
            "\"fri\"",
            "\"friday\"",
            "\"friday\" is not a day: use mon, tue, wed, thu, fri, sat or sun",
        ),
    ] {
        let lanes = good.replace(from, to);
        let outcome = check(&factory(name, &with("lanes.toml", &lanes)));
        assert_eq!(outcome.code, 1, "{name}: {}", outcome.stderr);
        assert!(
            outcome.stderr.starts_with("lanes.toml:") && outcome.stderr.contains(message),
            "{name}: {}",
            outcome.stderr
        );
    }
}

#[test]
fn a_sweep_table_passes_and_a_bad_one_names_its_line() {
    let good = "name = \"demo\"\n\n[sweep]\nevery = \"5m\"\nafter = \"30m\"\nagent = \"implementer\"\nrepo = \"owner/priory\"\nscripts = [{ run = \"docker system prune -f\", when = \"disk\", timeout = \"2m\" }]\n";
    let ok = check(&factory("sweep-ok", &with("factory.toml", good)));
    let resource = good.replace("when = \"disk\"", "when = \"swap\"");
    let bad_resource = check(&factory("sweep-resource", &with("factory.toml", &resource)));
    let agent = good.replace("agent = \"implementer\"", "agent = \"sweeper\"");
    let bad_agent = check(&factory("sweep-agent", &with("factory.toml", &agent)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(bad_resource.code, 1);
    assert!(
        bad_resource.stderr.starts_with(
            "factory.toml:8:53: unknown variant `swap`, expected one of `memory`, `disk`, `cpu`"
        ),
        "{}",
        bad_resource.stderr
    );
    assert_eq!(bad_agent.code, 1);
    assert_eq!(
        bad_agent.stderr,
        "factory.toml:3: the sweeper agent `sweeper` does not exist\n"
    );
    let repo = good.replace("owner/priory", "priory");
    let bad_repo = check(&factory("sweep-repo", &with("factory.toml", &repo)));
    assert_eq!(
        (bad_repo.code, bad_repo.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[sweep] repo` needs to be `owner/name`\n"
        )
    );
}

#[test]
fn build_output_paths_must_stay_inside_the_worktree() {
    let text = |build: &str| {
        format!(
            "name = \"demo\"\n\n[sweep]\nreclaim = \"60GB\"\n\n[repos.\"owner/repo\"]\nbuild = [{build}]\n"
        )
    };
    let ok = check(&factory(
        "build-ok",
        &with("factory.toml", &text("\"target\", \"web/dist\"")),
    ));
    let up = check(&factory(
        "build-up",
        &with("factory.toml", &text("\"../x\"")),
    ));
    let root = check(&factory(
        "build-root",
        &with("factory.toml", &text("\"/tmp\"")),
    ));
    let empty = check(&factory(
        "build-empty",
        &with("factory.toml", &text("\"\"")),
    ));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    for (path, out) in [("../x", up), ("/tmp", root), ("", empty)] {
        assert_eq!(
            (out.code, out.stderr.as_str()),
            (
                1,
                format!("factory.toml:6: `[repos.\"owner/repo\"] build` path `{path}` needs to be a folder inside the worktree, with no `..`\n").as_str()
            )
        );
    }
}

#[test]
fn a_sweep_script_needs_when_or_every_and_a_valid_every() {
    let good = "name = \"demo\"\n\n[sweep]\nscripts = [\n  { run = \"nh clean all\", every = \"4h\" },\n  { run = \"cargo-prune\", every = \"7d\", when = \"disk\" },\n]\n";
    let ok = check(&factory("sweep-every-ok", &with("factory.toml", good)));
    let neither = good.replace(", every = \"4h\"", "");
    let bad_neither = check(&factory("sweep-neither", &with("factory.toml", &neither)));
    let malformed = good.replace("\"4h\"", "\"soon\"");
    let bad_every = check(&factory(
        "sweep-every-bad",
        &with("factory.toml", &malformed),
    ));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (bad_neither.code, bad_neither.stderr.as_str()),
        (
            1,
            "factory.toml:3: the sweep script `nh clean all` needs `when`, `every` or both\n"
        )
    );
    assert_eq!(bad_every.code, 1);
    assert!(
        bad_every
            .stderr
            .starts_with("factory.toml:5:35: \"soon\" is not a duration such as 90s, 15m or 2h"),
        "{}",
        bad_every.stderr
    );
}

#[test]
fn a_sweep_script_runs_every_10_seconds_at_most_and_every_36500_days_at_least() {
    let least =
        "name = \"demo\"\n\n[sweep]\nscripts = [{ run = \"nh clean all\", every = \"10s\" }]\n";
    let ok = check(&factory("sweep-least", &with("factory.toml", least)));
    let under = least.replace("\"10s\"", "\"9s\"");
    let refused = check(&factory("sweep-under", &with("factory.toml", &under)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (refused.code, refused.stderr.as_str()),
        (
            1,
            "factory.toml:3: the sweep script `nh clean all` has `every` 9s: it needs to be 10s or more\n"
        )
    );

    let most = least.replace("\"10s\"", "\"36500d\"");
    let ok = check(&factory("sweep-most", &with("factory.toml", &most)));
    let over = least.replace("\"10s\"", "\"36501d\"");
    let refused = check(&factory("sweep-over", &with("factory.toml", &over)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (refused.code, refused.stderr.as_str()),
        (
            1,
            "factory.toml:3: the sweep script `nh clean all` has `every` 3153686400s: it needs to be 36500d or less\n"
        )
    );
}

#[test]
fn a_memory_gate_limit_passes_in_both_files_and_a_bad_one_names_its_line() {
    let gate = |file: &str, line: &str| match file {
        "factory.toml" => format!("name = \"demo\"\n\n[memory]\n{line}\n"),
        _ => format!("platform = {{ os = \"linux\" }}\n\n[memory]\n{line}\n"),
    };
    for (file, name) in [
        ("factory.toml", "factory"),
        ("runners/laptop.toml", "runner"),
    ] {
        let run = |case: &str, line: &str| {
            let text = gate(file, line);
            let mut files = valid();
            files.retain(|(path, _)| *path != file);
            files.push((file, &text));
            check(&factory(&format!("give-up-{name}-{case}"), &files))
        };

        for limit in ["10m", "59m"] {
            let ok = run("ok", &format!("give_up_after = \"{limit}\""));
            assert_eq!((ok.code, ok.stderr.as_str()), (0, ""), "{file}");
        }
        let long = run("long", "give_up_after = \"1h\"");
        assert_eq!(
            (long.code, long.stderr),
            (
                1,
                format!(
                    "{file}:3: `[memory] give_up_after` is below 1h, the default timeout of a gated command\n"
                )
            )
        );
        let bad = run("bad", "give_up_after = \"soon\"");
        assert_eq!(bad.code, 1);
        assert!(
            bad.stderr
                .contains("\"soon\" is not a duration such as 90s, 15m or 2h"),
            "{}",
            bad.stderr
        );
        let unknown = run("unknown", "give_up = \"10m\"");
        assert_eq!(unknown.code, 1);
        assert!(
            unknown.stderr.contains("unknown field `give_up`"),
            "{}",
            unknown.stderr
        );
    }
}

#[test]
fn repository_recipes_pass_and_a_bad_one_names_its_line() {
    let good = "name = \"demo\"\n\n[repos.\"owner/repo\"]\nsetup = { argv = [\"npm\", \"ci\"], timeout = \"15m\" }\nresume = { shell = \"npm ci --prefer-offline\" }\nteardown = { shell = \"docker compose down\" }\n";
    let ok = check(&factory("recipes-ok", &with("factory.toml", good)));
    let bad = |name: &str, from: &str, to: &str| {
        let text = good.replace(from, to);
        check(&factory(name, &with("factory.toml", &text)))
    };
    let both = bad(
        "recipes-both",
        "argv = [\"npm\", \"ci\"]",
        "argv = [\"npm\"], shell = \"npm ci\"",
    );
    let empty = bad("recipes-empty", "argv = [\"npm\", \"ci\"]", "argv = []");
    let repo = bad("recipes-repo", "owner/repo", "repo");
    let merge = bad(
        "recipes-merge",
        "docker compose down",
        "gh pr merge --squash",
    );
    let unknown = bad("recipes-unknown", "teardown =", "cleanup =");

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (both.code, both.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[repos.\"owner/repo\"] setup` needs one of `argv` or `shell`, not both\n"
        )
    );
    assert_eq!(
        (empty.code, empty.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[repos.\"owner/repo\"] setup` needs a program in `argv`\n"
        )
    );
    assert_eq!(
        (repo.code, repo.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[repos]` key `repo` needs to be `owner/name`\n"
        )
    );
    assert_eq!(
        (merge.code, merge.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[repos.\"owner/repo\"] teardown` runs `gh pr merge --squash`, which the guard `gh-pr-merge` holds irreversible: a recipe runs with no person's approval\n"
        )
    );
    assert_eq!(unknown.code, 1);
    assert!(
        unknown.stderr.contains("unknown field `cleanup`"),
        "{}",
        unknown.stderr
    );
}

#[test]
fn an_agent_disk_that_is_not_a_size_names_its_line() {
    let agent = AGENT.replace(
        "session = \"per-task\"\n",
        "session = \"per-task\"\ndisk = \"lots\"\n",
    );

    let outcome = check(&factory(
        "bad-disk",
        &with("agents/implementer/agent.md", &agent),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "agents/implementer/agent.md:5:8: \"lots\" is not a size such as 512MB or 6GB\n"
    );
}

#[test]
fn desk_repeat_takes_a_duration_of_1_minute_or_more() {
    let good = "name = \"demo\"\n\n[desk]\nrepeat = \"1m\"\n";
    let ok = check(&factory("repeat-ok", &with("factory.toml", good)));
    let short = good.replace("\"1m\"", "\"30s\"");
    let short = check(&factory("repeat-short", &with("factory.toml", &short)));
    let soon = good.replace("\"1m\"", "\"soon\"");
    let soon = check(&factory("repeat-soon", &with("factory.toml", &soon)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (short.code, short.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[desk] repeat` is under 1 minute: it would notify a person every few seconds\n"
        )
    );
    assert_eq!(soon.code, 1);
    assert!(
        soon.stderr
            .starts_with("factory.toml:4:10: \"soon\" is not a duration such as 90s, 15m or 2h"),
        "{}",
        soon.stderr
    );
}

#[test]
fn ci_timeout_under_10_minutes_is_refused_on_its_line() {
    let ok = check(&factory(
        "ci-timeout-ok",
        &with("factory.toml", "name = \"demo\"\nci_timeout = \"10m\"\n"),
    ));
    let short = check(&factory(
        "ci-timeout-short",
        &with("factory.toml", "name = \"demo\"\nci_timeout = \"5m\"\n"),
    ));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (short.code, short.stderr.as_str()),
        (
            1,
            "factory.toml:2: `ci_timeout` is under 10 minutes: a head with no checks finishes its gate only 5 minutes after the pull request's last update\n"
        )
    );
}

#[test]
fn a_handler_agent_passes_and_an_unknown_or_codex_one_names_its_line() {
    let good = "name = \"demo\"\nhandler = \"implementer\"\nstalled = \"10m\"\n";
    let ok = check(&factory("handler-ok", &with("factory.toml", good)));
    let unknown = good.replace("\"implementer\"", "\"watcher\"");
    let bad_agent = check(&factory("handler-agent", &with("factory.toml", &unknown)));
    let codex = "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\n";
    let mut files = with("factory.toml", good);
    files.retain(|(path, _)| *path != "agents/implementer/agent.md");
    files.push(("agents/implementer/agent.md", codex));
    let bad_harness = check(&factory("handler-codex", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (bad_agent.code, bad_agent.stderr.as_str()),
        (
            1,
            "factory.toml:2: the handler agent `watcher` does not exist\n"
        )
    );
    assert_eq!(
        (bad_harness.code, bad_harness.stderr.as_str()),
        (
            1,
            "factory.toml:2: the handler agent `implementer` needs harness = \"claude-code\"\n"
        )
    );
}

#[test]
fn a_search_table_names_a_known_summarizer_and_one_embedder() {
    let good = "name = \"demo\"\n[search]\ntldr = \"implementer\"\nembeddings = true\n";
    let ok = check(&factory("search-ok", &with("factory.toml", good)));
    let unknown = good.replace("\"implementer\"", "\"summarizer\"");
    let bad_agent = check(&factory("search-agent", &with("factory.toml", &unknown)));
    let both = format!("{good}model = \"m\"\ncommand = \"c\"\n");
    let two_embedders = check(&factory("search-both", &with("factory.toml", &both)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (bad_agent.code, bad_agent.stderr.as_str()),
        (
            1,
            "factory.toml:2: the summarizer agent `summarizer` does not exist\n"
        )
    );
    assert_eq!(
        (two_embedders.code, two_embedders.stderr.as_str()),
        (
            1,
            "factory.toml:2: [search] names both a model and a command: keep one\n"
        )
    );
}

#[test]
fn a_view_with_an_unknown_panel_names_its_file_and_line() {
    let view = "[layout]\ntabs = [\n  { panel = \"desk\" },\n  { panel = \"kanban\" },\n]\n";

    let outcome = check(&factory("bad-view", &with("views/default.toml", view)));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "views/default.toml:4:13: unknown variant `kanban`, expected one of `desk`, `asks`, `inbox`, `queue`, `tasks`, `runs`, `terminal`, `workflow`, `reports`, `costs`\n"
    );
}

#[test]
fn a_view_with_an_empty_container_names_its_file_and_line() {
    let view = "[layout]\nrow = [\n  { panel = \"desk\" },\n  { tabs = [] },\n]\n";

    let outcome = check(&factory("empty-view", &with("views/default.toml", view)));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "views/default.toml:4:3: a row, column or tabs needs at least one child\n"
    );
}

#[test]
fn check_refuses_a_bad_link_regex_a_missing_group_and_a_non_https_template() {
    let settings = r#"name = "demo"

[links]
'\b([A-Z]{2,5}-\d+)\b' = "https://linear.app/acme/issue/$1"
'(unclosed' = "https://example.com/$1"
'\bPR-(\d+)\b' = "https://example.com/$1/$2"
'\bdoc-(\d+)\b' = "http://example.com/$1"
'\bbig-(\d+)\b' = "https://example.com/$18446744073709551616"
'\bgo:(\S+)' = "https://$1/"
'\brepo:(\S+)' = "https://{repo}.example.com/$1"
'\bslash:(\S+)' = 'https://\/$1/'
"#;

    let outcome = check(&factory("bad-links", &with("factory.toml", settings)));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome
            .stderr
            .contains("factory.toml:3: `[links]` `(unclosed` is not a regex:"),
        "{}",
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains(
            "factory.toml:3: `[links]` `\\bPR-(\\d+)\\b` names group $2, but the regex has 1 group\n"
        ),
        "{}",
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains(
            "factory.toml:3: `[links]` `\\bdoc-(\\d+)\\b` links to `http://example.com/$1`: a link starts with `https://`\n"
        ),
        "{}",
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains(
            "factory.toml:3: `[links]` `\\bbig-(\\d+)\\b` names group $18446744073709551616, but the regex has 1 group\n"
        ),
        "{}",
        outcome.stderr
    );
    for (regex, url) in [
        ("\\bgo:(\\S+)", "https://$1/"),
        ("\\brepo:(\\S+)", "https://{repo}.example.com/$1"),
        ("\\bslash:(\\S+)", "https://\\/$1/"),
    ] {
        let message = format!(
            "factory.toml:3: `[links]` `{regex}` links to `{url}`: a link's host is fixed, with no group or `{{repo}}` in it\n"
        );
        assert!(outcome.stderr.contains(&message), "{}", outcome.stderr);
    }
    assert!(!outcome.stderr.contains("linear.app"), "{}", outcome.stderr);
}

#[test]
fn a_request_table_passes_and_an_unknown_workflow_or_band_is_refused() {
    let good = "name = \"demo\"\n\n[request]\nworkflow = \"implement\"\nband = \"today\"\n";
    let ok = check(&factory("request-ok", &with("factory.toml", good)));
    let unknown = good
        .replace("\"implement\"", "\"groom\"")
        .replace("\"today\"", "\"someday\"");
    let bad = check(&factory("request-unknown", &with("factory.toml", &unknown)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(bad.code, 1);
    assert_eq!(
        bad.stderr,
        "factory.toml:3: `[request] workflow` `groom` does not exist\n\
         factory.toml:3: `[request] band` `someday` is not one of blocker, now, today, later\n"
    );
}

#[test]
fn a_request_default_passes_even_when_its_workflow_opts_out() {
    let good = "name = \"demo\"\n\n[request]\nworkflow = \"implement\"\n";
    let opted_out = format!("requestable = false\n{WORKFLOW}");
    let mut files = with("factory.toml", good);
    files.retain(|(path, _)| *path != "workflows/implement.toml");
    files.push(("workflows/implement.toml", &opted_out));

    let outcome = check(&factory("request-opted-out", &files));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn a_batch_workflow_needs_a_human_step_after_a_model_step() {
    let good = "name = \"demo\"\n\n[batch]\nworkflow = \"implement\"\nentries = \"implement\"\n";
    let ok = check(&factory("batch-ok", &with("factory.toml", good)));
    let plan_only = "start = \"plan\"\n\n[[steps]]\nid = \"plan\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Plan.\"\neffect = \"read\"\nnext = { planned = \"done\" }\n";
    let mut files = with("factory.toml", good);
    files.push(("workflows/plan.toml", plan_only));
    let no_go_toml = good.replace("workflow = \"implement\"", "workflow = \"plan\"");
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", &no_go_toml));
    let no_go = check(&factory("batch-no-go", &files));
    let unknown = good.replace("entries = \"implement\"", "entries = \"groom\"");
    let bad = check(&factory("batch-unknown", &with("factory.toml", &unknown)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (no_go.code, no_go.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[batch] workflow` `plan` needs a human step after a model step: the go that starts the batch\n"
        )
    );
    assert_eq!(
        (bad.code, bad.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[batch] entries` `groom` does not exist\n"
        )
    );
}

#[test]
fn a_slack_shortcut_needs_users_with_slack_ids() {
    let good = "name = \"demo\"\n\n[slack.shortcut]\nusers = [\"U0123ABCD\", \"W0456\"]\n";
    let ok = check(&factory("shortcut-ok", &with("factory.toml", good)));
    let none = good.replace("\"U0123ABCD\", \"W0456\"", "");
    let empty = check(&factory("shortcut-empty", &with("factory.toml", &none)));
    let malformed = good.replace("W0456", "sam");
    let bad = check(&factory("shortcut-bad", &with("factory.toml", &malformed)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (empty.code, empty.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[slack.shortcut] users` is empty, so nobody could use the shortcut\n"
        )
    );
    assert_eq!(
        (bad.code, bad.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[slack.shortcut] users` `sam` is not a Slack user id such as U0123ABCD\n"
        )
    );
}

#[test]
fn a_hands_off_trigger_needs_a_lead() {
    let trigger = format!("{TRIGGER}intervention = \"hands-off\"\n");

    let outcome = check(&factory(
        "hands-off-no-lead",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:8: `intervention = \"hands-off\"` needs a `lead`: the agent that answers asks in the person's place\n"
    );
}

#[test]
fn a_lead_is_a_claude_code_agent_with_a_shared_session() {
    let trigger = format!("{TRIGGER}intervention = \"hands-off\"\nlead = \"implementer\"\n");

    let outcome = check(&factory(
        "per-task-lead",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:9: lead `implementer` needs harness = \"claude-code\" and session = \"shared\"\n"
    );
}

#[test]
fn a_hands_off_trigger_with_a_shared_lead_passes() {
    let lead = AGENT.replace("session = \"per-task\"", "session = \"shared\"");
    let trigger = format!("{TRIGGER}intervention = \"hands-off\"\nlead = \"lead\"\n");
    let mut files = with("triggers/agent-label.toml", &trigger);
    files.push(("agents/lead/agent.md", &lead));

    let outcome = check(&factory("shared-lead", &files));

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
}
