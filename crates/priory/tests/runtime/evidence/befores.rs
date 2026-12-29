//! A `record` command run before the change too, at the merge-base, so each item has its before
//! (docs/daemon/evidence.md, "Before and after").

use super::*;

/// A `record` command that draws the side it runs on, and one more page before the change only.
const SIDES: &str = "#!/bin/sh\nout=\"$PRIORY_EVIDENCE\"\n\
echo \"$PRIORY_SIDE $PRIORY_COMMIT\" >> \"$(dirname \"$0\")/sides\"\n\
printf '\\211PNG\\r\\n\\032\\n%s' \"$PRIORY_SIDE\" > \"$out/login.png\"\n\
echo \"The login page, $PRIORY_SIDE\" > \"$out/login.png.caption\"\n\
if [ \"$PRIORY_SIDE\" = before ]; then\n\
  printf '\\211PNG\\r\\n\\032\\ngone' > \"$out/gone.png\"; echo Gone > \"$out/gone.png.caption\"\n\
fi\n";

#[test]
fn record_before_draws_the_merge_base_beside_the_head_and_leaves_the_worktree() {
    let workflow = RECORDED.replace(
        "record = \"record\"\n",
        "record = \"record\"\nrecord_before = true\n",
    );
    let mut setup = Setup::recording("evidence-before", &workflow, SIDES);
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start_recording();
    setup.written("fake/submitted");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let base = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
    let base = String::from_utf8(base.stdout).unwrap().trim().to_owned();
    fs::write(worktree.join("login.html"), "<p>new</p>\n").unwrap();
    for args in [
        &["add", "login.html"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "login",
        ],
    ] {
        assert!(git(&worktree).args(args).status().unwrap().success());
    }
    fs::write(worktree.join("draft.txt"), "not committed\n").unwrap();
    let status = || {
        let output = git(&worktree)
            .args(["status", "--porcelain", "--untracked-files=all"])
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let (status_before, head) = (status(), setup.head());
    assert_ne!(head, base);

    setup.release("hold-call");
    let result = setup.recorded(1);

    assert_eq!(result["record"]["state"], "recorded", "{result}");
    assert_eq!(
        result["record"]["before"],
        json!({
            "state": "recorded",
            "reason": "gone.png: no item of that name at the head",
            "commit_sha": base,
        })
    );
    let sides = fs::read_to_string(setup.dir.join("factory/sides")).unwrap();
    assert_eq!(sides, format!("before {base}\nafter {head}\n"));
    let items = setup.evidence(1);
    let shown: Vec<_> = items
        .iter()
        .map(|item| {
            (
                item["caption"].clone(),
                item["commit_sha"].clone(),
                item["before"].clone(),
            )
        })
        .collect();
    let after = items[0]["id"].as_i64().unwrap();
    assert_eq!(
        shown,
        [
            (
                json!("The login page, after"),
                json!(head),
                json!(after + 1)
            ),
            (json!("The login page, before"), json!(base), json!(null)),
        ]
    );
    assert_eq!(status(), status_before, "the task's worktree changed");
    assert_eq!(setup.head(), head);
}

/// The recorder of docs/daemon/evidence.md: the head's login.png names login-before.png as its
/// before in its `.shot` file, and both sides draw both files.
const NAMED: &str = "#!/bin/sh\nout=\"$PRIORY_EVIDENCE\"\n\
for name in login login-before; do\n\
  printf '\\211PNG\\r\\n\\032\\n%s %s' \"$name\" \"$PRIORY_SIDE\" > \"$out/$name.png\"\n\
  echo \"The $name page, $PRIORY_SIDE\" > \"$out/$name.png.caption\"\n\
done\n\
if [ \"$PRIORY_SIDE\" = after ]; then\n\
  printf '{\"viewport\": {\"width\": 390, \"height\": 844}, \"scheme\": \"dark\", \"replaces\": \"login-before.png\"}' > \"$out/login.png.shot\"\n\
fi\n";

#[test]
fn a_before_whose_head_names_its_own_before_is_left_out_so_none_shows_as_current() {
    let workflow = RECORDED.replace(
        "record = \"record\"\n",
        "record = \"record\"\nrecord_before = true\n",
    );
    let mut setup = Setup::recording("evidence-before-named", &workflow, NAMED);
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start_recording();
    setup.written("fake/submitted");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(worktree.join("login.html"), "<p>new</p>\n").unwrap();
    for args in [
        &["add", "login.html"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "login",
        ],
    ] {
        assert!(git(&worktree).args(args).status().unwrap().success());
    }

    setup.release("hold-call");
    let result = setup.recorded(1);

    let before = &result["record"]["before"];
    assert_eq!(before["state"], "recorded", "{result}");
    assert_eq!(
        before["reason"],
        "login.png: the head's item of that name names its own before in its .shot file"
    );
    let items = setup.evidence(1);
    let base = before["commit_sha"].as_str().unwrap();
    let befores: Vec<i64> = items
        .iter()
        .filter_map(|item| item["before"].as_i64())
        .collect();
    for item in items.iter().filter(|item| item["commit_sha"] == base) {
        let id = item["id"].as_i64().unwrap();
        assert!(
            befores.contains(&id),
            "item {id} made before shows as current: {items:?}"
        );
    }
    assert_eq!(items.len(), 3, "{items:?}");
}
