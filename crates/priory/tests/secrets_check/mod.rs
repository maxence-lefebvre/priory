//! `priory check` on `[secrets.<name>]` and the `secrets` an agent or a step names.

use super::*;

const SECRETS: &str = "name = \"demo\"\n\n[secrets.review]\nenv = \"FAKE_REVIEW_TOKEN\"\nas = \"GH_TOKEN\"\n\n\
                       [secrets.write]\nenv = \"FAKE_WRITE_TOKEN\"\nas = \"GH_TOKEN\"\n";

fn agent(secrets: &str) -> String {
    format!(
        "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\nsecrets = [{secrets}]\n+++\n# Implementation\n"
    )
}

fn checked(name: &str, settings: &str, agent: &str) -> Outcome {
    let mut files = with("agents/implementer/agent.md", agent);
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", settings));
    check(&factory(name, &files))
}

#[test]
fn an_agent_that_names_a_declared_secret_passes() {
    let outcome = checked("secrets-valid", SECRETS, &agent("\"review\""));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn a_declared_secret_with_a_bad_name_a_daemon_secret_or_a_bad_repo_names_its_line() {
    let factory = "name = \"demo\"\n\n[secrets.bad]\nenv = \"not a name\"\nas = \"PRIORY_TOKEN\"\nrepos = [\"nowhere\"]\n";

    let outcome = checked("secrets-declared", factory, &agent("\"bad\""));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:3: secret `bad` has `env` `not a name`, which is not a variable name\n\
         factory.toml:3: secret `bad` has `as` `PRIORY_TOKEN`, which holds a secret of the daemon\n\
         factory.toml:3: secret `bad` has `repos` entry `nowhere`, which is not `owner/name`\n"
    );
}

#[test]
fn an_agent_that_names_an_undeclared_secret_or_two_under_one_as_names_its_line() {
    let outcome = checked(
        "secrets-named",
        SECRETS,
        &agent("\"review\", \"write\", \"missing\""),
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "agents/implementer/agent.md:4: agent `implementer` gets `GH_TOKEN` from both secret `review` and secret `write`\n\
         agents/implementer/agent.md:4: agent `implementer` names secret `missing`, which `factory.toml` does not declare\n"
    );
}

#[test]
fn two_secrets_under_one_as_pass_for_different_repositories_and_fail_for_the_same_one() {
    let per_repo = |there: &str| {
        format!(
            "name = \"demo\"\n\n[secrets.here]\nenv = \"FAKE_HERE\"\nas = \"GH_TOKEN\"\nrepos = [\"owner/repo\"]\n\n\
             [secrets.there]\nenv = \"FAKE_THERE\"\nas = \"GH_TOKEN\"\nrepos = [{there}]\n\n[repos.\"owner/other\"]\nbuild = []\n"
        )
    };

    let apart = checked(
        "secrets-repos-apart",
        &per_repo("\"owner/other\""),
        &agent("\"here\", \"there\""),
    );
    let overlapping = checked(
        "secrets-repos-overlap",
        &per_repo("\"owner/other\", \"owner/repo\""),
        &agent("\"here\", \"there\""),
    );

    assert_eq!((apart.code, apart.stderr.as_str()), (0, ""));
    assert_eq!(overlapping.code, 1);
    assert_eq!(
        overlapping.stderr,
        "agents/implementer/agent.md:4: agent `implementer` gets `GH_TOKEN` from both secret `here` and secret `there`\n"
    );
}

#[test]
fn a_step_names_secrets_only_for_its_run_or_record_command() {
    let workflow = "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\nagent = \"implementer\"\n\
                    prompt = \"Implement the issue.\"\neffect = \"reversible\"\nsecrets = [\"review\", \"missing\"]\n\
                    next = { passed = \"done\", failed = \"stop\" }\n";
    let mut files = with("workflows/implement.toml", workflow);
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", SECRETS));

    let outcome = check(&factory("secrets-step", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:3: step `implement` of workflow `implement` names secret `missing`, which `factory.toml` does not declare\n\
         workflows/implement.toml:3: step `implement` of workflow `implement` names `secrets`, which only a `run` action or a `record` command gets\n"
    );
}

#[test]
fn a_cloud_agent_cannot_take_secrets() {
    let cloud = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-cloud\"\nsecrets = [\"review\"]\n+++\n# Implementation\n";

    let outcome = checked("secrets-cloud", SECRETS, cloud);

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.contains(
            "agents/implementer/agent.md:4: harness = \"claude-cloud\" cannot take `secrets`: Priory cannot set a cloud session's environment\n"
        ),
        "{}",
        outcome.stderr
    );
}

#[test]
fn explain_lists_each_agents_secrets_and_the_variables_it_gets() {
    let implementer = agent("\"review\"");
    let mut files = with("agents/implementer/agent.md", &implementer);
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", SECRETS));
    files.push((
        "agents/reviewer/agent.md",
        "+++\ndescription = \"Reviews.\"\nharness = \"claude-code\"\n+++\n# Review\n",
    ));
    let dir = factory("secrets-explain", &files);

    let output = harness::priory()
        .args(["check", "--explain"])
        .arg(&dir)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains(
            "agent\tsecrets\tgets\nimplementer\treview\tGH_TOKEN\nreviewer\t-\tthe person's own credentials\n"
        ),
        "{stdout}"
    );
}

#[test]
fn a_repos_entry_matches_its_repository_in_any_case_and_one_no_repository_names_warns() {
    let factory = "name = \"demo\"\n\n[secrets.here]\nenv = \"FAKE_HERE\"\nas = \"GH_TOKEN\"\nrepos = [\"Owner/Repo\", \"owner/nowhere\"]\n\n\
                   [secrets.there]\nenv = \"FAKE_THERE\"\nas = \"GH_TOKEN\"\nrepos = [\"OWNER/REPO\"]\n";

    let alone = checked("secrets-repos-case", factory, &agent("\"here\""));
    let both = checked(
        "secrets-repos-case-overlap",
        factory,
        &agent("\"here\", \"there\""),
    );

    let warned = "warning: factory.toml:3: secret `here` has `repos` entry `owner/nowhere`, which no `[repos]` key, trigger or sweep names, so a run gets it only for a task that names that repository\n";
    assert_eq!((alone.code, alone.stderr.as_str()), (0, warned));
    assert_eq!(both.code, 1);
    assert!(
        both.stderr.contains(
            "agents/implementer/agent.md:4: agent `implementer` gets `GH_TOKEN` from both secret `here` and secret `there`\n"
        ),
        "{}",
        both.stderr
    );
}

#[test]
fn staged_secrets_that_are_declared_pass() {
    let factory = format!("{SECRETS}\n[staged]\nsecrets = [\"review\"]\n");

    let outcome = checked("staged-valid", &factory, &agent("\"write\""));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn staged_secrets_that_are_undeclared_or_two_under_one_as_name_the_staged_line() {
    let factory = format!("{SECRETS}\n[staged]\nsecrets = [\"review\", \"write\", \"missing\"]\n");

    let outcome = checked("staged-named", &factory, &agent("\"review\""));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:11: `[staged]` gets `GH_TOKEN` from both secret `review` and secret `write`\n\
         factory.toml:11: `[staged]` names secret `missing`, which `factory.toml` does not declare\n"
    );
}

#[test]
fn a_staged_table_without_secrets_fails() {
    let factory = format!("{SECRETS}\n[staged]\n");

    let outcome = checked("staged-missing", &factory, &agent("\"review\""));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.contains("missing field `secrets`"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_preview_that_names_an_undeclared_secret_names_the_preview_line() {
    let factory = format!(
        "{SECRETS}\n[preview]\ncommand = \"preview\"\nlisten = \"127.0.0.1:7350\"\nsecrets = [\"missing\"]\n"
    );

    let outcome = checked("preview-named", &factory, &agent("\"review\""));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.contains(
            "factory.toml:11: `[preview]` names secret `missing`, which `factory.toml` does not declare\n"
        ),
        "{}",
        outcome.stderr
    );
}
