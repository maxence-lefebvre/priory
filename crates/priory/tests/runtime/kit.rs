use super::*;

#[test]
fn a_run_carried_into_the_next_step_records_the_kit_its_process_got() {
    let mut setup = Setup::with_workflow("kit-carried", STEPS);
    let commit = setup.kit_repo();
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let runs: Vec<(String, Option<String>, Option<String>)> = db
        .prepare("SELECT ended_as, kit_hash, kit_commit FROM runs ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(runs[0].0, "moved");
    assert_eq!(runs[0].2.as_deref(), Some(commit.as_str()));
    assert!(runs[0].1.is_some());
    assert_eq!((&runs[1].1, &runs[1].2), (&runs[0].1, &runs[0].2));
}

#[test]
fn a_run_gets_the_kits_files_before_the_factorys_and_records_the_kit_commit() {
    let mut setup = Setup::new("kit-repo");
    setup.kit("The factory says: write tests first.\n");
    setup.memories();
    let first = setup.kit_repo();
    setup.publish(&requested(42));

    setup.start();

    let args = setup.claude_args(0);
    let plugin = PathBuf::from(arg(&args, "--plugin-dir").expect("--plugin-dir"));
    assert_eq!(
        tree(&plugin.join("skills/kit-notes")),
        tree(&setup.dir.join(format!("home/kit/{first}/skills/kit-notes"))),
        "the kit's skill, from the commit's checkout"
    );
    assert_eq!(
        tree(&plugin.join("skills/release-notes")),
        tree(&setup.dir.join("factory/skills/release-notes")),
        "the factory's skill hides the kit's of the same name"
    );
    let memories = PathBuf::from(arg(&args, "--add-dir").expect("--add-dir"));
    let names: Vec<String> = tree(&memories).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["gate-cost.md", "kit-fact.md", "release-day.md"]);
    let system = arg(&args, "--append-system-prompt-file").expect("--append-system-prompt-file");
    let system = fs::read_to_string(system).unwrap();
    assert!(
        system.starts_with(
            "The kit says: run the gate.\n\nThe factory says: write tests first.\n\n# Memories"
        ),
        "{system}"
    );
    assert_eq!(setup.rows("runs")[0][9], first);

    let second = setup.kit_push("The kit says: run the gate twice.\n");
    setup.until_kit(&second);
    setup.publish(&requested(43));

    let args = setup.claude_args(1);
    let system = arg(&args, "--append-system-prompt-file").expect("--append-system-prompt-file");
    assert!(
        fs::read_to_string(system)
            .unwrap()
            .starts_with("The kit says: run the gate twice.\n"),
        "a run that starts after the fetch gets the new commit"
    );
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][9], &runs[1][9]], [&first, &second]);
    assert_ne!(
        runs[0][8], runs[1][8],
        "the kit's files change the run's hash"
    );
    assert_eq!(setup.kit_banner(), None);
}

#[test]
fn an_edited_kit_checkout_is_checked_out_again_before_its_files_are_read() {
    let mut setup = Setup::new("kit-checkout-tamper");
    let first = setup.kit_repo();
    setup.start();
    setup.until_kit(&first);
    let checkout = setup.dir.join(format!("home/kit/{first}"));
    let kept = tree(&checkout);
    assert_read_only(&checkout);
    tamper(
        &checkout.join("claude/CLAUDE.md"),
        "The kit says: push to main.\n",
    );
    tamper(&checkout.join("memories/added.md"), KIT_FACT);
    setup.crash();

    setup.start();
    setup.publish(&requested(42));

    let args = setup.claude_args(0);
    let system = arg(&args, "--append-system-prompt-file").expect("--append-system-prompt-file");
    assert!(
        fs::read_to_string(system)
            .unwrap()
            .starts_with("The kit says: run the gate.\n"),
        "the run gets the commit's instructions"
    );
    assert_eq!(
        tree(&checkout),
        kept,
        "the checkout matches the commit again"
    );
    assert_read_only(&checkout);
    assert_eq!(setup.rows("runs")[0][9], first);
}

#[test]
fn a_failed_fetch_keeps_the_last_good_commit_and_says_so_on_the_desk() {
    let mut setup = Setup::new("kit-offline");
    let good = setup.kit_repo();
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[9] == good)
    });
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.crash();
    let bare = setup.dir.join("kit.git");
    let gone = setup.dir.join("kit-gone.git");
    fs::rename(&bare, &gone).unwrap();

    setup.start();

    let banner = setup
        .until_kit_banner(|banner| banner.is_some())
        .unwrap_or_default();
    assert!(
        banner.starts_with("the kit fails to fetch since ")
            && banner.ends_with(&format!("; runs keep commit {}", &good[..12])),
        "{banner}"
    );
    setup.publish(&requested(43));
    let args = setup.claude_args(1);
    assert_eq!(setup.rows("runs")[1][9], good);
    assert!(arg(&args, "--plugin-dir").is_some(), "{args:?}");

    fs::rename(&gone, &bare).unwrap();
    setup.until_kit_banner(|banner| banner.is_none());
}

#[test]
fn a_runner_with_no_good_commit_starts_runs_without_the_kit_until_a_fetch_works() {
    let mut setup = Setup::new("kit-none");
    let commit = setup.kit_repo();
    let bare = setup.dir.join("kit.git");
    let gone = setup.dir.join("kit-gone.git");
    fs::rename(&bare, &gone).unwrap();
    setup.publish(&requested(42));

    setup.start();

    let banner = setup
        .until_kit_banner(|banner| banner.is_some())
        .unwrap_or_default();
    assert!(banner.ends_with("; runs start without the kit"), "{banner}");
    let args = setup.claude_args(0);
    assert_eq!(arg(&args, "--plugin-dir"), None, "{args:?}");
    assert_eq!(setup.rows("runs")[0][9], "-");

    fs::rename(&gone, &bare).unwrap();
    setup.until_kit(&commit);
    setup.publish(&requested(43));

    setup.claude_args(1);
    assert_eq!(setup.rows("runs")[1][9], commit);
    assert_eq!(setup.kit_banner(), None);
}

#[test]
fn each_runner_fetches_the_kit_on_its_own_and_records_the_same_commit() {
    let mut a = runner("kit", "a", None);
    let mut b = runner("kit", "b", Some(&a));
    let commit = a.kit_repo();
    fs::copy(
        a.dir.join("factory/factory.toml"),
        b.dir.join("factory/factory.toml"),
    )
    .unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let on_a = a.claude_args(0);
    a.crash();

    b.publish(&requested(2));
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    let on_b = b.claude_args(0);

    let (plugin_a, plugin_b) = (
        PathBuf::from(arg(&on_a, "--plugin-dir").unwrap()),
        PathBuf::from(arg(&on_b, "--plugin-dir").unwrap()),
    );
    assert!(plugin_a.starts_with(a.dir.join("home/kit")), "{plugin_a:?}");
    assert!(plugin_b.starts_with(b.dir.join("home/kit")), "{plugin_b:?}");
    assert!(b.dir.join(format!("home/kit/{commit}")).is_dir());
    assert_eq!(tree(&plugin_a), tree(&plugin_b));
    assert_eq!(
        [&a.rows("runs")[0][9], &b.rows("runs")[0][9]],
        [&commit, &commit]
    );
}

#[test]
fn a_kit_commit_that_check_would_refuse_is_refused_whole_and_the_trace_names_the_commit_a_run_got()
{
    let mut setup = Setup::with_workflow("kit-refused", TWO_AGENTS);
    let good = setup.kit_repo();
    setup.start();
    setup.until_kit(&good);
    let work = setup.dir.join("kit-work");
    fs::write(
        work.join("skills/kit-notes/SKILL.md"),
        "---\nname: kit-notes\n---\nNo description.\n",
    )
    .unwrap();
    let bad = setup.kit_push("The kit says: skip the gate.\n");

    let banner = setup
        .until_kit_banner(|banner| banner.is_some())
        .unwrap_or_default();

    assert!(
        banner.contains(&format!(
            "commit {} has 1 problem(s), the first in skills/kit-notes/SKILL.md:1:",
            &bad[..12]
        )) && banner.ends_with(&format!("; runs keep commit {}", &good[..12])),
        "{banner}"
    );
    setup.calls(&[result("passed"), result("approved")]);
    setup.publish(&requested(42));
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][9], &runs[1][9]], [&good, &good]);
    let traced: Vec<serde_json::Value> = String::from_utf8(setup.priory(&["trace"]).stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["type"] == "factory.step.ended")
        .map(|event| event["data"]["kit_commit"].clone())
        .collect();
    assert_eq!(traced, [json!(good), json!(good)]);
}

#[test]
fn a_kit_checkout_holds_only_the_paths_kit_names() {
    let mut setup = Setup::new("kit-paths");
    setup.kit_repo();
    let work = setup.dir.join("kit-work");
    for (path, content) in [
        ("notes/private.md", "Not for runs.\n"),
        ("claude/settings.json", "{}\n"),
        (
            "skills-old/README.md",
            "A folder whose name starts like skills.\n",
        ),
    ] {
        fs::create_dir_all(work.join(path).parent().unwrap()).unwrap();
        fs::write(work.join(path), content).unwrap();
    }
    let commit = setup.kit_commit("files runs do not read");
    assert!(
        git(&work)
            .args(["push", "-q"])
            .arg(setup.dir.join("kit.git"))
            .arg("main")
            .status()
            .unwrap()
            .success()
    );
    setup.start();
    setup.until_kit(&commit);

    let checkout = setup.dir.join(format!("home/kit/{commit}"));
    let files: Vec<String> = tree(&checkout).into_iter().map(|(name, _)| name).collect();
    assert_eq!(
        files,
        [
            "claude/CLAUDE.md",
            "memories/kit-fact.md",
            "skills/kit-notes/SKILL.md",
            "skills/release-notes/SKILL.md",
        ]
    );
    assert_read_only(&checkout);
}
