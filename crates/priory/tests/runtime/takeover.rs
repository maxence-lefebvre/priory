use super::*;
use crate::memories::memories_day;

/// The file the daily pull request writes for the candidate `remember("kit-fact", text)`.
fn kit_fact(text: &str) -> String {
    format!("---\nname: kit-fact\ndescription: \"What kit-fact says.\"\n---\n{text}\n")
}

impl Setup {
    /// Commits each of `versions` of `memories/kit-fact.md` in turn, `None` deleting it, dated long
    /// before any accept, then pushes them to `kit.git` and returns the last commit.
    fn kit_fact_history(&self, versions: &[Option<&str>]) -> String {
        let work = self.dir.join("kit-work");
        let file = work.join("memories/kit-fact.md");
        for (at, version) in versions.iter().enumerate() {
            match version {
                Some(text) => fs::write(&file, kit_fact(text)).unwrap(),
                None => fs::remove_file(&file).unwrap(),
            }
            let message = format!("kit-fact version {at}");
            for args in [
                &["add", "-A"][..],
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "commit",
                    "-qm",
                    &message,
                ],
            ] {
                let status = git(&work)
                    .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
                    .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
                    .args(args)
                    .status()
                    .unwrap();
                assert!(status.success());
            }
        }
        self.push_kit()
    }

    /// Pushes the kit's work folder to `kit.git` and returns its commit.
    fn push_kit(&self) -> String {
        let work = self.dir.join("kit-work");
        let bare = self.dir.join("kit.git");
        assert!(
            git(&work)
                .args(["push", "-q", bare.to_str().unwrap(), "main"])
                .status()
                .unwrap()
                .success()
        );
        let head = git(&work).args(["rev-parse", "HEAD"]).output().unwrap();
        String::from_utf8(head.stdout).unwrap().trim().to_owned()
    }

    /// Accepts the one pending candidate `kit-fact` with `text`, then waits for a kit fetch after it.
    fn accept_kit_fact(&self, text: &str) {
        let candidates = self.until_candidates(|candidates| {
            candidates.len() == 1 && candidates[0]["state"] == "pending"
        });
        self.decide("accept", &candidate(&candidates, "kit-fact", Some(text)));
        self.until_kit(&self.kit_push("The kit says: run the gate twice.\n"));
    }

    /// Merges the daily pull request into the kit's `main`, then commits a person's edit of the
    /// memory on top of it.
    fn merge_then_edit(&self, edit: &str) {
        self.publish(&memories_day("2026-11-22T06:00:00Z"));
        assert_eq!(self.until_actions(1)[0][4], "opened");
        let work = self.dir.join("kit-work");
        let bare = self.dir.join("kit.git");
        for args in [
            &["fetch", "-q", bare.to_str().unwrap(), "priory/memories"][..],
            &["merge", "-q", "--ff-only", "FETCH_HEAD"],
        ] {
            assert!(git(&work).args(args).status().unwrap().success());
        }
        assert_eq!(
            fs::read_to_string(work.join("memories/kit-fact.md")).unwrap(),
            kit_fact("The kit moved to Mercurial.")
        );
        self.until_kit(&self.push_kit());
        fs::write(work.join("memories/kit-fact.md"), kit_fact(edit)).unwrap();
        self.kit_commit("a person edits the merged memory");
        self.until_kit(&self.push_kit());
    }
}

#[test]
fn an_accepted_memory_whose_text_the_kit_held_before_a_forget_reaches_runs_until_the_kit_holds_it_again()
 {
    let mut a = runner("takeover-forgot", "a", None);
    a.kit_repo();
    a.memories_pr();
    let history = a.kit_fact_history(&[Some("The kit moved to Mercurial."), None]);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[json!([
        remember("kit-fact", "The kit moved to Mercurial."),
        ask()
    ])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until_kit(&history);
    a.accept_kit_fact("The kit moved to Mercurial.");
    a.publish(&requested(2));

    assert_eq!(
        remembered(&a.claude_args(1)),
        [(
            "kit-fact.md".to_owned(),
            "The kit moved to Mercurial.".to_owned()
        )],
        "the kit's head lacks the file, so its old history takes nothing over"
    );

    a.merge_then_edit("The kit moved back to git.");
    a.publish(&requested(3));
    assert_eq!(
        remembered(&a.claude_args(2)),
        [(
            "kit-fact.md".to_owned(),
            "The kit moved back to git.".to_owned()
        )],
        "once the kit's head held the accepted file, a later edit in the kit reaches runs"
    );
}

#[test]
fn an_accepted_revert_to_a_text_the_kit_held_before_reaches_runs_until_the_kit_holds_it_again() {
    let mut a = runner("takeover-revert", "a", None);
    a.kit_repo();
    a.memories_pr();
    let history = a.kit_fact_history(&[
        Some("The kit moved to Mercurial."),
        Some("The kit moved to Fossil."),
    ]);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[json!([
        remember("kit-fact", "The kit moved to Mercurial."),
        ask()
    ])]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until_kit(&history);
    a.accept_kit_fact("The kit moved to Mercurial.");
    a.publish(&requested(2));

    assert_eq!(
        remembered(&a.claude_args(1)),
        [(
            "kit-fact.md".to_owned(),
            "The kit moved to Mercurial.".to_owned()
        )],
        "the kit's head holds another text, so the revert keeps reaching runs"
    );

    a.merge_then_edit("The kit moved back to git.");
    a.publish(&requested(3));
    assert_eq!(
        remembered(&a.claude_args(2)),
        [(
            "kit-fact.md".to_owned(),
            "The kit moved back to git.".to_owned()
        )],
        "once the kit's head held the accepted file, a later edit in the kit reaches runs"
    );
}
