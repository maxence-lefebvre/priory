//! `priory ask NAME JSON` takes text from outside sessions: it stores the ask or refuses it.

#[allow(dead_code)]
mod harness;

use proptest::prelude::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn priory(dir: &Path, name: &str, fields: &str) -> std::process::Output {
    ask(dir, &[name, fields], None)
}

/// `priory ask ARGS`, with `PRIORY_FACTORY` set to `factory` when given.
fn ask(dir: &Path, args: &[&str], factory: Option<&Path>) -> std::process::Output {
    let mut command = harness::priory();
    if let Some(factory) = factory {
        command.env("PRIORY_FACTORY", factory);
    }
    command
        .arg("ask")
        .args(args)
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("PRIORY_HOME", dir.join("home"))
        .env("HERDR_BUS_DB", dir.join("bus.db"))
        .output()
        .unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    priory_runtime::runtime::remove_sealed(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn any_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        "\\PC{0,60}".prop_map(Value::from),
        proptest::collection::vec(any::<char>(), 0..3000)
            .prop_map(|chars| Value::from(chars.into_iter().collect::<String>())),
    ];
    leaf.prop_recursive(4, 32, 5, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            proptest::collection::vec(("[a-z_]{1,12}", inner), 0..4)
                .prop_map(|pairs| Value::Object(pairs.into_iter().collect())),
        ]
    })
}

fn fields() -> impl Strategy<Value = String> {
    let names = prop_oneof![
        Just("question".to_owned()),
        Just("title".to_owned()),
        Just("options".to_owned()),
        Just("text".to_owned()),
        Just("command".to_owned()),
        "[a-z_]{1,12}",
    ];
    prop_oneof![
        "\\PC{0,200}",
        any_value().prop_map(|value| value.to_string()),
        proptest::collection::vec((names, any_value()), 0..8)
            .prop_map(|pairs| Value::Object(pairs.into_iter().collect()).to_string()),
        (1..5000usize).prop_map(|depth| format!("{}0{}", "[".repeat(depth), "]".repeat(depth))),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn an_ask_of_any_name_and_shape_is_stored_or_refused_without_panicking(
        name in prop_oneof!["[A-Za-z0-9._-]{1,120}", "\\PC{0,130}"],
        fields in fields(),
    ) {
        let dir = scratch("ask-fuzz");
        let output = priory(&dir, &name, &fields);
        let stderr = String::from_utf8_lossy(&output.stderr);
        prop_assert!(!stderr.contains("panicked"), "{stderr}");
        prop_assert!(output.status.code().is_some_and(|code| code != 101), "{output:?}");
    }
}

#[test]
fn a_question_stores_the_ask() {
    let dir = scratch("ask-ok");
    let output = priory(
        &dir,
        "cache.ship",
        &json!({ "question": "Ship?" }).to_string(),
    );
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_link_with_no_factory_to_check_it_against_is_stored_with_a_warning() {
    let dir = scratch("ask-link-unchecked");
    let missing = dir.join("no-factory");
    let fields = json!({ "question": "Ship?" }).to_string();
    let link = ["--link", "Review=https://claude.ai/artifact/abc"];

    let unset = ask(&dir, &["cache.unset", &fields, link[0], link[1]], None);
    let unloaded = ask(
        &dir,
        &["cache.missing", &fields, link[0], link[1]],
        Some(&missing),
    );
    let plain = ask(&dir, &["cache.plain", &fields], None);

    assert!(unset.status.success(), "{unset:?}");
    assert_eq!(
        String::from_utf8_lossy(&unset.stderr),
        "priory ask: PRIORY_FACTORY is unset, so the links are checked against no secrets\n"
    );
    assert!(unloaded.status.success(), "{unloaded:?}");
    assert_eq!(
        String::from_utf8_lossy(&unloaded.stderr),
        format!(
            "priory ask: the factory at {} does not load, so the links are checked against no secrets\n",
            missing.display()
        )
    );
    assert!(plain.status.success(), "{plain:?}");
    assert_eq!(
        String::from_utf8_lossy(&plain.stderr),
        "",
        "an ask with no links warns of nothing"
    );
}

#[test]
fn a_link_checked_against_a_factory_that_loads_warns_of_nothing() {
    let dir = scratch("ask-link-checked");
    let factory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/review");
    let fields = json!({ "question": "Ship?" }).to_string();
    let output = ask(
        &dir,
        &[
            "cache.checked",
            &fields,
            "--link",
            "Review=https://claude.ai/artifact/abc",
        ],
        Some(&factory),
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}
