use super::*;

const KIT_TOML: &str = "name = \"demo\"\n\n[kit]\nrepo = \"git@github.com:owner/abbey.git\"\n";

fn skill(name: &str, description: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n---\nDo it.\n")
}

/// A kit checkout whose `skills/` holds `skills`, each a name and its `SKILL.md`.
fn kit(name: &str, skills: &[(&str, String)]) -> PathBuf {
    let files: Vec<(String, &str)> = skills
        .iter()
        .map(|(skill, text)| (format!("skills/{skill}/SKILL.md"), text.as_str()))
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    factory(&format!("{name}-kit"), &files)
}

/// A factory with `[kit]` when `with_kit` holds and the skill `a`, whose implementer runs on
/// `harness` with the frontmatter line `line`.
fn kit_factory(name: &str, harness: &str, line: &str, with_kit: bool) -> PathBuf {
    let agent = format!(
        "+++\ndescription = \"Implements one task.\"\nharness = \"{harness}\"\n{line}\n+++\nMake the smallest correct change.\n"
    );
    let a = skill("a", "Does a.");
    let mut files = valid();
    if with_kit {
        files[0] = ("factory.toml", KIT_TOML);
    }
    files[1] = ("agents/implementer/agent.md", &agent);
    files.push(("skills/a/SKILL.md", &a));
    factory(name, &files)
}

fn check_args(dir: &Path, args: &[&Path]) -> Outcome {
    let nowhere = Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-herdr");
    let output = harness::priory()
        .arg("check")
        .arg(dir)
        .args(args.iter().flat_map(|kit| [Path::new("--kit"), kit]))
        .env("HERDR_APP_HOME", nowhere)
        .output()
        .unwrap();
    Outcome {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

#[test]
fn check_with_a_kit_refuses_a_name_nobody_holds_and_accepts_the_kits() {
    let dir = kit_factory(
        "kit-names",
        "claude-code",
        "skills = [\"a\", \"c\", \"review-coments\"]",
        true,
    );
    let kit = kit("kit-names", &[("c", skill("c", "Does c."))]);

    let without = check_args(&dir, &[]);
    let with = check_args(&dir, &[&kit]);

    assert_eq!((without.code, without.stderr.as_str()), (0, ""));
    assert_eq!(with.code, 1);
    assert_eq!(
        with.stderr,
        "agents/implementer/agent.md:4: `skills` names `review-coments`, which neither this factory nor the kit holds: a, c\n"
    );
}

#[test]
fn check_with_a_kit_warns_of_each_factory_skill_that_hides_the_kits() {
    let dir = kit_factory("kit-hides", "claude-code", "skills = [\"a\"]", true);
    let kit = kit("kit-hides", &[("a", skill("a", "The kit's a."))]);

    let outcome = check_args(&dir, &[&kit]);

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        "warning: the factory's skill a hides the kit's\n"
    );
}

#[test]
fn check_with_a_kit_counts_its_skills_toward_a_codex_agents_limit() {
    let dir = kit_factory("kit-codex", "codex", "", true);
    let kit = kit("kit-codex", &[("c", skill("c", &"d".repeat(9000)))]);

    let without = check_args(&dir, &[]);
    let with = check_args(&dir, &[&kit]);

    assert_eq!((without.code, without.stderr.as_str()), (0, ""));
    assert_eq!(with.code, 1);
    assert!(
        with.stderr.starts_with(
            "agents/implementer/agent.md:3: a codex agent takes the skill index and its own prompt on its command line"
        ),
        "{}",
        with.stderr
    );
}

#[test]
fn check_with_a_kit_needs_kit_settings_and_reports_the_kits_own_problems_under_its_folder() {
    let plain = kit_factory("kit-unset", "claude-code", "", false);
    let dir = kit_factory("kit-broken", "claude-code", "", true);
    let kit = kit("kit-broken", &[("c", "---\nname: c\n---\nDo it.\n".into())]);

    let unset = check_args(&plain, &[&kit]);
    let broken = check_args(&dir, &[&kit]);

    assert_eq!(unset.code, 1);
    assert_eq!(
        unset.stderr,
        "factory.toml: `--kit` needs `[kit]`, which names the paths of the kit to read\n"
    );
    assert_eq!(broken.code, 1);
    assert!(
        broken.stderr.starts_with(&format!(
            "{}:1: a skill's frontmatter needs a `description`",
            kit.join("skills/c/SKILL.md").display()
        )),
        "{}",
        broken.stderr
    );
}

#[test]
fn check_and_flows_refuse_a_kit_folder_that_does_not_exist() {
    let dir = kit_factory("kit-missing", "claude-code", "skills = [\"a\"]", true);
    let missing = dir.join("no-such-kit");
    let error = format!(
        "{}: is not a folder, so `--kit` has no kit to read\n",
        missing.display()
    );

    let check = check_args(&dir, &[&missing]);
    let flows = harness::priory()
        .arg("flows")
        .arg(&dir)
        .arg("--json")
        .arg("--kit")
        .arg(&missing)
        .output()
        .unwrap();

    assert_eq!(check.code, 1);
    assert_eq!(check.stderr, error);
    assert_eq!(flows.status.code(), Some(1));
    assert_eq!(String::from_utf8(flows.stderr).unwrap(), error);
}

/// The factory of `kit_factory` without a kit, its agent on `harness` with the frontmatter line `line`, with
/// `skills = <list>` added to the workflow's step `step`.
fn step_skills(name: &str, harness: &str, line: &str, step: &str, list: &str) -> Outcome {
    let dir = kit_factory(name, harness, line, false);
    let b = skill("b", "Does b.");
    fs::create_dir_all(dir.join("skills/b")).unwrap();
    fs::write(dir.join("skills/b/SKILL.md"), b).unwrap();
    let anchor = format!("id = \"{step}\"\n");
    let workflow = WORKFLOW.replacen(&anchor, &format!("{anchor}skills = {list}\n"), 1);
    fs::write(dir.join("workflows/implement.toml"), workflow).unwrap();
    check(&dir)
}

#[test]
fn a_step_skills_list_narrows_its_agents_list_and_names_only_skills_someone_holds() {
    let narrows = step_skills(
        "step-narrows",
        "claude-code",
        "skills = [\"a\", \"b\"]",
        "implement",
        "[\"b\"]",
    );
    let outside = step_skills(
        "step-outside",
        "claude-code",
        "skills = [\"a\"]",
        "implement",
        "[\"b\"]",
    );
    let unknown = step_skills("step-unknown", "claude-code", "", "implement", "[\"zz\"]");
    let twice = step_skills(
        "step-twice",
        "claude-code",
        "",
        "implement",
        "[\"a\", \"a\"]",
    );

    assert_eq!((narrows.code, narrows.stderr.as_str()), (0, ""));
    assert_eq!(outside.code, 1);
    assert_eq!(
        outside.stderr,
        "workflows/implement.toml:4: step `implement`: `skills` names `b`, which its agent's `skills` lacks: a\n"
    );
    assert_eq!(unknown.code, 1);
    assert_eq!(
        unknown.stderr,
        "workflows/implement.toml:4: step `implement`: `skills` names `zz`, which is not a skill of this factory: a, b\n"
    );
    assert_eq!(
        twice.stderr,
        "workflows/implement.toml:4: step `implement`: `skills` names `a` twice\n"
    );
}

#[test]
fn skills_on_a_step_without_an_agent_or_whose_agent_shares_its_session_or_runs_in_the_cloud_fails_the_check()
 {
    let human = step_skills("step-human", "claude-code", "", "approve-pr", "[\"a\"]");
    let shared = step_skills(
        "step-shared",
        "claude-code",
        "session = \"shared\"",
        "implement",
        "[\"a\"]",
    );

    let cloud = step_skills("step-cloud", "claude-cloud", "", "implement", "[\"a\"]");

    assert!(
        cloud
            .stderr
            .contains("step `implement`: a cloud step cannot have `skills`"),
        "{}",
        cloud.stderr
    );
    assert_eq!(human.code, 1);
    assert_eq!(
        human.stderr,
        "workflows/implement.toml:12: step `approve-pr`: only a model step with an `agent` has `skills`\n"
    );
    assert_eq!(shared.code, 1, "{}", shared.stderr);
    assert!(
        shared.stderr.contains(
            "step `implement`: a step whose agent shares its session cannot have `skills`"
        ),
        "{}",
        shared.stderr
    );
}

/// `priory flows <dir> --json`, with `--kit <kit>` when given, parsed.
fn flows(dir: &Path, kit: Option<&Path>) -> serde_json::Value {
    let mut command = harness::priory();
    command.arg("flows").arg(dir).arg("--json");
    if let Some(kit) = kit {
        command.arg("--kit").arg(kit);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn flows_lists_the_skills_each_step_gets_with_their_source_and_the_kits_with_kit() {
    let dir = kit_factory(
        "flows-skills",
        "claude-code",
        "skills = [\"a\", \"c\"]",
        true,
    );
    let kit = kit(
        "flows-skills",
        &[
            ("a", skill("a", "The kit's a.")),
            ("c", skill("c", "Does c.")),
        ],
    );

    let without = flows(&dir, None);
    let with = flows(&dir, Some(&kit));

    let skills = |flows: &serde_json::Value| flows["workflows"][0]["steps"][0]["skills"].clone();
    assert_eq!(
        skills(&without),
        serde_json::json!([
            { "name": "a", "source": "factory" },
            { "name": "c", "source": null },
        ])
    );
    assert_eq!(without["kit"], serde_json::Value::Null);
    assert_eq!(
        skills(&with),
        serde_json::json!([
            { "name": "a", "source": "factory" },
            { "name": "c", "source": "kit" },
        ])
    );
    assert_eq!(with["kit"], serde_json::json!(kit.display().to_string()));
    assert_eq!(
        without["workflows"][0]["steps"][1].get("skills"),
        None,
        "a human step runs no agent"
    );
}
