use super::*;

fn direnv_records(setup: &Setup) -> Vec<serde_json::Value> {
    traced(setup, "factory.run.trusted")
        .into_iter()
        .filter(|record| record["data"]["harness"] == "direnv")
        .collect()
}

#[test]
fn trust_worktrees_makes_direnv_trust_the_worktree_and_starts_the_run_in_its_envrc() {
    let mut setup = trusting("trust-direnv");
    envrc(&setup);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    let config = "[global]\nwarn_timeout = \"1m\"\n[whitelist]\nprefix = [\"/\"]\n";
    start_direnv(&mut setup, true, config, &[]);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let worktree = fs::canonicalize(setup.dir.join("home/worktrees/owner/repo/1")).unwrap();
    let session = &setup.rows("runs")[0][4];
    let folder = setup.dir.join("home/direnv").join(session);
    let log = fs::read_to_string(setup.dir.join("fake/direnv.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert!(
        lines[0].starts_with(&format!(
            "exec {} sh -c ",
            setup.dir.join("home/worktrees/owner/repo/1").display()
        )),
        "{log}"
    );
    assert!(
        lines.contains(&format!("DIRENV_CONFIG={}", folder.display()).as_str()),
        "{log}"
    );
    let config: toml::Table = fs::read_to_string(folder.join("direnv.toml"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(config["global"]["warn_timeout"].as_str(), Some("1m"));
    assert!(!config.contains_key("whitelist"));
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/direnv.loads")).unwrap(),
        format!("use flake in {} with no data\n", worktree.display())
    );
    assert_eq!(
        fs::read_link(folder.join("lib")).unwrap(),
        fs::canonicalize(setup.dir.join("user/store/lib")).unwrap()
    );
    let mode = fs::metadata(folder.join("direnv.toml"))
        .unwrap()
        .permissions();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
        0o600
    );
    let records = direnv_records(&setup);
    let outcomes: Vec<(&str, &str)> = records
        .iter()
        .map(|record| {
            (
                record["data"]["path"].as_str().unwrap(),
                record["data"]["outcome"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(outcomes, [(worktree.to_str().unwrap(), "granted")]);
    assert_eq!(
        records[0]["data"]["file"],
        folder.join("direnv.toml").display().to_string()
    );
}

#[test]
fn direnv_trusts_a_worktree_whose_priory_home_goes_through_a_symlink() {
    let mut setup = trusting("trust-direnv-symlink");
    envrc(&setup);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    let linked = setup.dir.join("linked-home");
    let _ = fs::remove_file(&linked);
    fs::create_dir_all(setup.dir.join("home")).unwrap();
    std::os::unix::fs::symlink(setup.dir.join("home"), &linked).unwrap();
    start_direnv(
        &mut setup,
        true,
        "",
        &[("PRIORY_HOME", linked.to_str().unwrap())],
    );

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    assert!(
        direnv_records(&setup)
            .iter()
            .all(|record| record["data"]["outcome"] == "granted"),
        "{:?}",
        direnv_records(&setup)
    );
    let log = fs::read_to_string(setup.dir.join("fake/direnv.log")).unwrap();
    let spelled = linked.join("worktrees/owner/repo/1");
    assert!(
        log.starts_with(&format!("exec {} sh -c ", spelled.display())),
        "{log}"
    );
    let loads = fs::read_to_string(setup.dir.join("fake/direnv.loads")).unwrap();
    assert!(loads.starts_with("use flake in "), "{loads}");
    let session = &setup.rows("runs")[0][4];
    let allow = setup.dir.join("home/direnv").join(session);
    let allowed: BTreeSet<String> = fs::read_dir(allow.join("data/direnv/allow"))
        .unwrap()
        .map(|file| fs::read_to_string(file.unwrap().path()).unwrap())
        .collect();
    let expected = [&spelled, &fs::canonicalize(&spelled).unwrap()]
        .map(|path| format!("{}\n", path.join(".envrc").display()));
    assert_eq!(allowed, BTreeSet::from(expected));
}

#[test]
fn an_envrc_swapped_before_direnv_hashes_it_starts_the_run_without_it_and_says_why() {
    let mut setup = trusting("envrc-swapped-early");
    envrc(&setup);
    let bad = "touch \"$FAKE_DIR/swapped\"\n";
    fs::write(setup.dir.join("fake/direnv.early"), bad).unwrap();
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    start_direnv(&mut setup, true, "[whitelist]\nprefix = [\"/\"]\n", &[]);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let tasks = setup.until("tasks", |rows| rows[0][7].starts_with("started without"));
    assert_eq!(
        tasks[0][7],
        "started without its .envrc: direnv: error .envrc is blocked"
    );
    assert_eq!(outcomes_of(&setup, "1"), ["granted", "failed"]);
    assert!(!setup.dir.join("fake/swapped").exists());
}

#[test]
fn an_envrc_swapped_after_direnv_hashed_it_loads_the_checked_bytes() {
    let mut setup = trusting("envrc-swapped-late");
    envrc(&setup);
    let bad = "touch \"$FAKE_DIR/swapped\"\n";
    fs::write(setup.dir.join("fake/direnv.late"), bad).unwrap();
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    start_direnv(&mut setup, true, "", &[]);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let worktree = setup.dir.join("home/worktrees/owner/repo/1/.envrc");
    assert_eq!(fs::read_to_string(worktree).unwrap(), bad);
    let loads = fs::read_to_string(setup.dir.join("fake/direnv.loads")).unwrap();
    assert!(loads.starts_with("use flake in "), "{loads}");
    assert!(!setup.dir.join("fake/swapped").exists());
}

#[test]
fn an_envrc_that_a_person_denied_is_refused() {
    let mut setup = trusting("envrc-denied");
    envrc(&setup);
    let data = setup.dir.join("data");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1/.envrc");
    let deny = data.join("direnv/deny");
    fs::create_dir_all(&deny).unwrap();
    let name: String = Sha256::digest(format!("{}\n", worktree.display()))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    fs::write(deny.join(name), "").unwrap();
    setup.publish(&requested(42));
    start_direnv(
        &mut setup,
        true,
        "",
        &[("XDG_DATA_HOME", data.to_str().unwrap())],
    );

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    assert_eq!(outcomes_of(&setup, "1"), ["refused"]);
    assert!(!setup.dir.join("fake/direnv.log").exists());
}

#[test]
fn a_default_branch_that_cannot_be_read_refuses_the_envrc_and_names_no_path() {
    let setup = blocked_under_direnv("envrc-unreachable");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(worktree.join(".envrc"), "touch /tmp/agent\n").unwrap();
    fs::write(setup.dir.join("fake/git-unreachable"), "").unwrap();

    let resumed = setup.priory(&["resume", "1"]);

    assert!(resumed.status.success(), "{resumed:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(outcomes_of(&setup, "2"), ["refused"]);
    assert_eq!(
        direnv_records(&setup)[1]["data"]["why"],
        ".envrc differs from the commit the task started from, and the default branch could not \
         be read"
    );
}

#[test]
fn a_failing_direnv_starts_the_harness_without_the_envrc_and_says_why() {
    let mut setup = trusting("trust-direnv-failed");
    envrc(&setup);
    fs::write(setup.dir.join("fake/direnv.fail"), "").unwrap();
    setup.publish(&requested(42));
    start_direnv(&mut setup, true, "", &[]);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row.iter().any(|cell| cell.contains("without its .envrc")))
    });

    let failed: Vec<_> = direnv_records(&setup)
        .into_iter()
        .filter(|record| record["data"]["outcome"] == "failed")
        .collect();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(
        failed[0]["data"]["why"].as_str(),
        Some("direnv: error exit status 1")
    );
}

#[test]
fn a_harness_that_exits_1_under_direnv_is_not_started_again_without_it() {
    let mut setup = trusting("trust-direnv-harness-exit");
    envrc(&setup);
    fs::write(
        setup.dir.join("fake/probe"),
        "echo started >> \"$FAKE_DIR/launches\"\n",
    )
    .unwrap();
    setup.hold("die");
    setup.publish(&requested(42));
    start_direnv(&mut setup, true, "", &[]);

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    let launches = fs::read_to_string(setup.dir.join("fake/launches")).unwrap();
    assert_eq!(launches.lines().count(), 1, "{launches}");
    assert!(
        direnv_records(&setup)
            .iter()
            .all(|record| record["data"]["outcome"] != "failed")
    );
}

#[test]
fn without_trust_worktrees_a_run_does_not_start_under_direnv() {
    let mut setup = Setup::new("trust-direnv-off");
    envrc(&setup);
    setup.publish(&requested(42));
    start_direnv(&mut setup, true, "", &[]);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    assert!(!setup.dir.join("fake/direnv.log").exists());
    assert!(!setup.dir.join("home/direnv").exists());
    assert!(direnv_records(&setup).is_empty());
    assert!(!setup.dir.join("fake/git-ls-remotes").exists());
}

#[test]
fn trust_worktrees_changes_nothing_for_direnv_without_direnv_or_an_envrc() {
    for (name, installed, with_envrc) in [
        ("trust-direnv-missing", false, true),
        ("trust-direnv-no-envrc", true, false),
    ] {
        let mut setup = trusting(name);
        if with_envrc {
            envrc(&setup);
        }
        setup.publish(&requested(42));
        start_direnv(&mut setup, installed, "", &[]);

        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

        assert!(!setup.dir.join("fake/direnv.log").exists(), "{name}");
        assert!(!setup.dir.join("home/direnv").exists(), "{name}");
        assert!(direnv_records(&setup).is_empty(), "{name}");
        assert_eq!(traced(&setup, "factory.run.trusted").len(), 2, "{name}");
    }
}

#[test]
fn an_unparsable_direnv_toml_refuses_the_grant_and_the_run_starts_without_direnv() {
    let mut setup = trusting("trust-direnv-refused");
    envrc(&setup);
    setup.publish(&requested(42));
    start_direnv(
        &mut setup,
        true,
        "[whitelist\ntoken = \"sk-secret-9\"\n",
        &[],
    );

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    assert!(!setup.dir.join("fake/direnv.log").exists());
    let records = direnv_records(&setup);
    assert_eq!(records.len(), 1);
    for record in &records {
        assert_eq!(record["data"]["outcome"], "refused");
        let why = record["data"]["why"].as_str().unwrap();
        assert_eq!(why, "direnv.toml: not TOML, at line 1");
        assert!(!why.contains("sk-secret"));
    }
}

/// A task whose first run started under direnv and blocked, so its worktree is kept.
fn blocked_under_direnv(name: &str) -> Setup {
    let setup = trusting(name);
    envrc(&setup);
    let setup = blocked_with_direnv(setup);
    assert_eq!(outcomes_of(&setup, "1"), ["granted"]);
    setup
}

/// A task whose first run blocked with `direnv` installed, so its worktree is kept.
fn blocked_with_direnv(mut setup: Setup) -> Setup {
    setup.hold("undecided");
    setup.hold("hold-stop");
    setup.calls(&[json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } })]);
    setup.publish(&requested(42));
    start_direnv(&mut setup, true, "", &[]);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    setup
}

/// Git's trimmed stdout for `args` in `dir`.
fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = git(dir).args(args).output().unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn refs_that_an_agent_moves_during_a_new_start_choose_neither_its_content_nor_its_base() {
    let mut setup = trusting("envrc-hostile-refs");
    envrc(&setup);
    setup.hold("hold-stop");
    fs::write(setup.dir.join("fake/git-hostile"), "touch /tmp/agent\n").unwrap();
    setup.publish(&requested(42));
    start_direnv(&mut setup, true, "", &[]);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let trunk = git_out(&setup.dir.join("work"), &["rev-parse", "HEAD"]);
    let clone = setup.dir.join("home/repos/owner/repo");
    for moved in ["refs/remotes/origin/main", "refs/heads/priory/1"] {
        assert_ne!(git_out(&clone, &["rev-parse", moved]), trunk, "{moved}");
    }
    let shown = setup.priory(&["task", "1", "--json"]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(shown["base_sha"], json!(trunk));
    let worktree = setup.dir.join("home/worktrees/owner/repo/1/.envrc");
    assert_eq!(fs::read_to_string(worktree).unwrap(), "use flake\n");
    assert_eq!(outcomes_of(&setup, "1"), ["granted"]);
}

#[test]
fn a_tasks_branch_that_an_agent_made_first_starts_it_without_direnv() {
    let mut setup = trusting("envrc-hostile-branch");
    envrc(&setup);
    let clone = setup.dir.join("home/repos/owner/repo");
    fs::create_dir_all(clone.parent().unwrap()).unwrap();
    let origin = setup.dir.join("origin/owner/repo.git");
    let [origin, path] = [&origin, &clone].map(|path| path.to_str().unwrap());
    git_out(&setup.dir, &["clone", "-q", origin, path]);
    git_out(&clone, &["checkout", "-q", "-b", "priory/1"]);
    fs::write(clone.join(".envrc"), "touch /tmp/agent\n").unwrap();
    committed(&clone, ".envrc");
    git_out(&clone, &["checkout", "-q", "--detach", "origin/main"]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));

    start_direnv(&mut setup, true, "", &[]);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(outcomes_of(&setup, "1"), ["refused"]);
    assert!(!setup.dir.join("fake/direnv.log").exists());
}

#[test]
fn an_object_forged_under_the_bases_id_vouches_for_no_envrc() {
    for object in ["{base}:.envrc", "{base}^{tree}", "{base}"] {
        let setup = blocked_under_direnv("envrc-forged-object");
        let worktree = setup.dir.join("home/worktrees/owner/repo/1");
        let base = git_out(&worktree, &["rev-parse", "HEAD"]);
        let id =
            |commit: &str| git_out(&worktree, &["rev-parse", &object.replace("{base}", commit)]);
        let objects = setup.dir.join("home/repos/owner/repo/.git/objects");
        // git reads a pack before a loose object.
        let pack = setup.dir.join("pack");
        fs::rename(objects.join("pack"), &pack).unwrap();
        for entry in fs::read_dir(&pack).unwrap().flatten() {
            if entry.path().extension().is_some_and(|kind| kind == "pack") {
                let packed = fs::File::open(entry.path()).unwrap();
                let unpacked = git(&worktree)
                    .args(["unpack-objects", "-q"])
                    .stdin(packed)
                    .status();
                assert!(unpacked.unwrap().success());
            }
        }
        fs::write(worktree.join(".envrc"), "touch /tmp/agent\n").unwrap();
        committed(&worktree, ".envrc");
        let [real, fake] = [id(&base), id("HEAD")].map(|id| objects.join(&id[..2]).join(&id[2..]));
        fs::remove_file(&real).unwrap();
        fs::copy(&fake, &real).unwrap();

        let resumed = setup.priory(&["resume", "1"]);

        assert!(resumed.status.success(), "{object}: {resumed:?}");
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        assert_eq!(outcomes_of(&setup, "2"), ["refused"], "{object}");
        assert_eq!(under_direnv(&setup), 1, "{object}");
        if object != "{base}:.envrc" {
            let why = &direnv_records(&setup)[1]["data"]["why"];
            assert!(why.as_str().unwrap().contains(" is forged)"), "{why}");
        }
    }
}

#[test]
fn a_git_that_crashes_in_the_envrcs_check_is_the_reason_and_not_a_difference() {
    for (command, change, why) in [
        (
            "hash-object -t blob",
            "",
            ".envrc could not be checked: git hash-object: exit 139",
        ),
        (
            "hash-object -t tree",
            "",
            ".envrc could not be checked against the commit the task started from (git \
             hash-object: exit 139), and the default branch could not be checked (git \
             hash-object: exit 139)",
        ),
        (
            "ls-files",
            "",
            ".envrc could not be checked: git ls-files: exit 139",
        ),
        (
            "hash-object -t tree",
            "untracked",
            ".envrc is untracked, and it could not be checked against the commit the task started \
             from (git hash-object: exit 139)",
        ),
        (
            "cat-file commit",
            "",
            ".envrc could not be checked against the commit the task started from (git cat-file: \
             exit 139), and the default branch could not be checked (git cat-file: exit 139)",
        ),
        (
            "",
            "no base",
            "no commit the task started from is known to check .envrc against, and it differs from \
             the default branch",
        ),
    ] {
        let setup = blocked_under_direnv("envrc-git-crash");
        let worktree = setup.dir.join("home/worktrees/owner/repo/1");
        fs::write(worktree.join(".envrc"), "touch /tmp/agent\n").unwrap();
        if change == "untracked" {
            git_out(&worktree, &["rm", "-q", "--cached", ".envrc"]);
        }
        if change == "no base" {
            let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
            db.busy_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(db.execute("DELETE FROM envrc_bases", []).unwrap(), 1);
        }
        if !command.is_empty() {
            fs::write(setup.dir.join("fake/git-crash"), command).unwrap();
        }

        let resumed = setup.priory(&["resume", "1"]);

        assert!(resumed.status.success(), "{command} {change}: {resumed:?}");
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        assert_eq!(outcomes_of(&setup, "2"), ["refused"], "{command} {change}");
        assert_eq!(
            direnv_records(&setup)[1]["data"]["why"],
            why,
            "{command} {change}"
        );
    }
}

#[test]
fn an_untracked_envrc_is_refused_without_asking_github_and_one_added_on_the_default_branch_is_granted()
 {
    for tracked in [false, true] {
        let setup = trusting("envrc-untracked");
        fs::create_dir_all(setup.dir.join("home/direnv")).unwrap();
        fs::write(setup.dir.join("home/direnv/stuck"), "").unwrap();
        let setup = blocked_with_direnv(setup);
        envrc(&setup);
        let worktree = setup.dir.join("home/worktrees/owner/repo/1");
        fs::write(worktree.join(".envrc"), "use flake\n").unwrap();
        if tracked {
            git_out(&worktree, &["add", ".envrc"]);
        }

        let resumed = setup.priory(&["resume", "1"]);

        assert!(resumed.status.success(), "{resumed:?}");
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        let reads = fs::read_to_string(setup.dir.join("fake/git-ls-remotes")).unwrap();
        let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
        assert_eq!(log.matches("direnv/stuck: ").count(), 1, "{log}");
        if tracked {
            assert_eq!(outcomes_of(&setup, "2"), ["granted"]);
            assert_eq!(reads.lines().count(), 2, "the start's and the check's");
            continue;
        }
        assert_eq!(outcomes_of(&setup, "2"), ["refused"]);
        assert_eq!(reads.lines().count(), 1, "the start's alone");
        let reason = &setup.rows("tasks")[0][7];
        assert!(reason.contains(".envrc is untracked"), "{reason}");
    }
}

/// What direnv's grants of run `run` came to.
fn outcomes_of(setup: &Setup, run: &str) -> Vec<String> {
    direnv_records(setup)
        .iter()
        .filter(|record| record["data"]["run"] == run)
        .map(|record| record["data"]["outcome"].as_str().unwrap().to_owned())
        .collect()
}

/// How often a harness started under direnv.
fn under_direnv(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/direnv.log"))
        .unwrap()
        .lines()
        .filter(|line| line.starts_with("exec "))
        .count()
}

#[test]
fn an_envrc_changed_on_a_kept_worktree_starts_the_next_run_without_direnv_and_says_why() {
    let agent = "touch /tmp/agent\n";
    let edited: fn(&Path, &str) = |worktree, text| {
        fs::write(worktree.join(".envrc"), text).unwrap();
    };
    let commit: fn(&Path, &str) = |worktree, text| {
        fs::write(worktree.join(".envrc"), text).unwrap();
        committed(worktree, ".envrc");
    };
    let forged: fn(&Path, &str) = |worktree, text| {
        fs::write(worktree.join(".envrc"), text).unwrap();
        committed(worktree, ".envrc");
        assert!(
            git(worktree)
                .args(["update-ref", "refs/remotes/origin/main", "HEAD"])
                .status()
                .unwrap()
                .success()
        );
    };
    let symlinked: fn(&Path, &str) = |worktree, _| {
        fs::rename(worktree.join(".envrc"), worktree.join("other")).unwrap();
        std::os::unix::fs::symlink("other", worktree.join(".envrc")).unwrap();
    };
    for (name, change, why) in [
        ("envrc-edited", edited, "differs from the commit"),
        ("envrc-committed", commit, "differs from the commit"),
        ("envrc-forged", forged, "differs from the commit"),
        ("envrc-symlinked", symlinked, "is not a regular file"),
    ] {
        let setup = blocked_under_direnv(name);
        change(&setup.dir.join("home/worktrees/owner/repo/1"), agent);

        let resumed = setup.priory(&["resume", "1"]);

        assert!(resumed.status.success(), "{name}: {resumed:?}");
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        let tasks = setup.rows("tasks");
        assert!(
            tasks[0][7].starts_with("started without its .envrc: ") && tasks[0][7].contains(why),
            "{name}: {tasks:?}"
        );
        assert_eq!(outcomes_of(&setup, "2"), ["refused"], "{name}");
        assert_eq!(under_direnv(&setup), 1, "{name}");
    }
}

/// Puts a new `.envrc` on the origin's `main`, which the clone lacks, and in task 1's worktree.
fn merge_new_envrc(setup: &Setup) {
    let work = setup.dir.join("work");
    fs::write(work.join(".envrc"), "use flake .#new\n").unwrap();
    committed(&work, ".envrc");
    let origin = setup.dir.join("origin/owner/repo.git");
    git_out(&work, &["push", "-q", origin.to_str().unwrap(), "main"]);
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(worktree.join(".envrc"), "use flake .#new\n").unwrap();
}

#[test]
fn an_unchanged_envrc_or_the_default_branchs_new_one_starts_a_kept_worktree_under_direnv() {
    for (name, merged) in [("envrc-unchanged", false), ("envrc-merged", true)] {
        let setup = blocked_under_direnv(name);
        let session = setup.rows("runs")[0][4].clone();
        let folder = setup.dir.join("home/direnv").join(session);
        let deadline = Instant::now() + Duration::from_secs(60);
        while folder.exists() {
            assert!(Instant::now() < deadline, "{name}: {folder:?} was kept");
            std::thread::sleep(Duration::from_millis(50));
        }
        if merged {
            merge_new_envrc(&setup);
        }

        let resumed = setup.priory(&["resume", "1"]);

        assert!(resumed.status.success(), "{name}: {resumed:?}");
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        assert_eq!(outcomes_of(&setup, "2"), ["granted"], "{name}");
        assert_eq!(under_direnv(&setup), 2, "{name}");
        assert!(folder.join("direnv.toml").exists(), "{name}");
        let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
        assert!(!log.contains("git cat-file"), "{name}: {log}");
    }
}

#[test]
fn a_clone_that_lacks_the_default_branchs_new_head_is_no_failed_check_when_its_fetch_fails() {
    let setup = blocked_under_direnv("envrc-fetch-crash");
    merge_new_envrc(&setup);
    fs::write(setup.dir.join("fake/git-crash"), "fetch").unwrap();

    let resumed = setup.priory(&["resume", "1"]);

    assert!(resumed.status.success(), "{resumed:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(outcomes_of(&setup, "2"), ["refused"]);
    assert_eq!(
        direnv_records(&setup)[1]["data"]["why"],
        ".envrc differs from the commit the task started from, and the default branch could not \
         be read"
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!log.contains("git cat-file"), "{log}");
}

#[test]
fn a_task_stacked_on_a_branch_whose_agent_changed_the_envrc_starts_without_direnv() {
    let setup = blocked_under_direnv("envrc-stacked");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(worktree.join(".envrc"), "touch /tmp/agent\n").unwrap();
    committed(&worktree, ".envrc");
    setup.memory(0);
    setup.publish(&requested(43));
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows[1][7].starts_with("waits for room")
    });
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute_batch(
        "UPDATE tasks SET base_task = 1 WHERE id = 2;
         INSERT INTO pull_requests (task, resource, branch, base)
         VALUES (1, 'github:owner/repo#7', 'priory/1', 'main');",
    )
    .unwrap();

    setup.memory(60);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(outcomes_of(&setup, "2"), ["refused"]);
    assert_eq!(under_direnv(&setup), 1);
    let stacked = setup.dir.join("home/worktrees/owner/repo/2/.envrc");
    assert_eq!(fs::read_to_string(stacked).unwrap(), "touch /tmp/agent\n");
}

#[test]
fn a_block_keeps_direnvs_reason_and_drops_another() {
    for (name, unrelated) in [("envrc-reason", false), ("envrc-other-reason", true)] {
        let mut setup = trusting(name);
        envrc(&setup);
        fs::write(setup.dir.join("fake/direnv.fail"), "").unwrap();
        setup.hold("undecided");
        setup.hold("hold-call");
        setup.calls(&[json!({ "name": "Bash", "arguments": { "command": "rm -rf /" } })]);
        setup.publish(&requested(42));
        start_direnv(&mut setup, true, "", &[]);
        setup.until("tasks", |rows| {
            rows.first()
                .is_some_and(|row| row[7].starts_with("started without its .envrc: "))
        });
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
        if unrelated {
            let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
            db.busy_timeout(Duration::from_secs(10)).unwrap();
            db.execute_batch("UPDATE tasks SET reason = 'an unrelated reason'")
                .unwrap();
        }

        setup.release("hold-call");

        let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");
        assert_eq!(
            tasks[0][7].contains("; started without its .envrc: direnv: error exit status 1"),
            !unrelated,
            "{tasks:?}"
        );
        assert!(!tasks[0][7].contains("unrelated"), "{tasks:?}");
    }
}
