//! What an item was made at: the viewport, the colour scheme and the item it replaces
//! (docs/daemon/evidence.md, "What an item was made at").

use super::*;

/// A `record` command that writes four PNGs: a before, an after that replaces it, one whose
/// `.shot` file names an unknown key and one that replaces a file it did not write. The before
/// also names the after it replaces, a loop that is refused.
const SHOTS: &str = "#!/bin/sh\nout=\"$PRIORY_EVIDENCE\"\n\
for name in before after bad odd; do\n\
  printf '\\211PNG\\r\\n\\032\\n%s' \"$name\" > \"$out/$name.png\"\n\
  printf 'The %s page\\n' \"$name\" > \"$out/$name.png.caption\"\n\
done\n\
printf '{\"viewport\": {\"width\": 390, \"height\": 844}, \"scheme\": \"light\", \"replaces\": \"after.png\"}' > \"$out/before.png.shot\"\n\
printf '{\"viewport\": {\"width\": 390, \"height\": 844}, \"scheme\": \"dark\", \"replaces\": \"before.png\"}' > \"$out/after.png.shot\"\n\
printf '{\"zoom\": 2}' > \"$out/bad.png.shot\"\n\
printf '{\"replaces\": \"missing.png\"}' > \"$out/odd.png.shot\"\n";

#[test]
fn a_shot_file_gives_its_item_a_viewport_a_scheme_and_the_item_it_replaces() {
    let mut setup = Setup::recording("evidence-shots", RECORDED, SHOTS);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start_recording();
    let address = setup.address();

    let result = setup.recorded(1);

    let reason = result["record"]["reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains("bad.png: its .shot file does not parse"),
        "{reason}"
    );
    assert!(
        reason.contains("odd.png.shot: it replaces missing.png, which is no other stored image"),
        "{reason}"
    );
    assert!(
        reason.contains("before.png.shot: item 1 already replaces item 2, in a loop"),
        "{reason}"
    );
    let (status, _, body) = get(&address, "/api/tasks/1", true);
    assert_eq!(status, 200);
    let task: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let shown: Vec<_> = task["results"][0]["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["caption"].as_str().unwrap().to_owned(),
                item["viewport"].clone(),
                item["scheme"].clone(),
                item["before"].clone(),
            )
        })
        .collect();
    let viewport = json!({ "width": 390, "height": 844 });
    // Items are stored in name order: after, before, odd.
    assert_eq!(
        shown,
        [
            (
                "The after page".to_owned(),
                viewport.clone(),
                json!("dark"),
                json!(2)
            ),
            (
                "The before page".to_owned(),
                viewport,
                json!("light"),
                json!(null)
            ),
            (
                "The odd page".to_owned(),
                json!(null),
                json!(null),
                json!(null)
            ),
        ]
    );
    assert_eq!(setup.evidence(1)[0]["before"], json!(2));
}

#[test]
fn an_agent_names_the_viewport_scheme_and_replaced_item_of_its_cast() {
    let mut setup = Setup::recording("evidence-add-shot", WORKFLOW, "#!/bin/sh\n");
    setup.calls(&[result("passed")]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start_recording();
    setup.written("fake/submitted");
    let session = setup.rows("runs")[0][4].clone();
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(worktree.join("old.cast"), cast("", &["before\r\n"])).unwrap();
    fs::write(worktree.join("new.cast"), cast("", &["after\r\n"])).unwrap();
    let add = |args: &[&str]| {
        setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .env("PRIORY_SESSION", &session)
            .current_dir(&worktree)
            .args(["evidence", "add"])
            .args(args)
            .output()
            .unwrap()
    };

    let first = add(&["old.cast", "--caption", "Before"]);
    let unknown = add(&["new.cast", "--caption", "After", "--replaces", "9"]);
    let sepia = add(&["new.cast", "--caption", "After", "--scheme", "sepia"]);
    let empty = add(&["new.cast", "--caption", "After", "--viewport", "0x40"]);
    let unread = add(&["new.cast", "--caption", "After", "--viewport", "wide"]);
    let second = add(&[
        "--viewport",
        "120x40",
        "new.cast",
        "--scheme",
        "dark",
        "--caption",
        "After",
        "--replaces",
        "1",
    ]);

    assert!(first.status.success(), "{}", stderr(&first));
    let refusals = [&unknown, &sepia, &empty].map(stderr);
    assert_eq!(
        refusals,
        [
            "priory evidence add: task 1 has no item 9 to replace\n",
            "priory evidence add: the scheme \"sepia\" is not light or dark\n",
            "priory evidence add: the viewport 0x40 is not 1 to 10000 pixels a side\n",
        ]
    );
    assert_eq!(unread.status.code(), Some(2), "{}", stderr(&unread));
    assert!(second.status.success(), "{}", stderr(&second));
    let items = setup.evidence(1);
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(
        [
            &items[0]["viewport"],
            &items[1]["viewport"],
            &items[1]["scheme"],
            &items[1]["before"]
        ],
        [
            &json!(null),
            &json!({ "width": 120, "height": 40 }),
            &json!("dark"),
            &json!(1)
        ]
    );
    setup.release("hold-call");
}
