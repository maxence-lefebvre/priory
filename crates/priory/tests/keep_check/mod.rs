//! `priory check` on a step's `keep` and the factory's `[keep]` table.

use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_model_step_with_keep_and_a_keep_table_passes() {
    let workflow = WORKFLOW.replace(
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\nkeep = true\n",
    );
    let mut files = with("workflows/implement.toml", &workflow);
    files.retain(|(path, _)| *path != "factory.toml");
    files.push((
        "factory.toml",
        "name = \"demo\"\n\n[keep]\nmax = 3\nidle = \"4h\"\n",
    ));

    let outcome = check(&factory("keep-valid", &files));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn keep_on_a_human_code_or_debate_step_is_refused() {
    let workflow = WORKFLOW
        .replace(
            "approves = [\"open-pr\"]\n",
            "approves = [\"open-pr\"]\nkeep = true\n",
        )
        .replace(
            "action = \"open-pr\"\n",
            "action = \"open-pr\"\nkeep = true\n",
        );
    let human_and_code = workflow_with("keep-human-code", WORKFLOW, &workflow);
    let debate = check(&debate_factory(
        "keep-debate",
        TWO,
        &format!("{READ}keep = true\n"),
    ));

    assert_eq!(
        (human_and_code.code, human_and_code.stderr.as_str()),
        (
            1,
            "workflows/implement.toml:12: step `approve-pr`: only a model step has `keep = true`\n\
             workflows/implement.toml:21: step `open-pr`: only a model step has `keep = true`\n"
        )
    );
    assert_eq!(
        (debate.code, debate.stderr.as_str()),
        (
            1,
            "workflows/implement.toml:3: step `debate`: a debate step cannot have `keep = true`: each debate turn is a run of its own\n"
        )
    );
}

#[test]
fn keep_on_a_step_whose_agent_shares_its_session_is_refused() {
    let workflow = WORKFLOW.replace(
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\nkeep = true\n",
    );
    let agent = AGENT.replace("session = \"per-task\"", "session = \"shared\"");
    let mut files = with("workflows/implement.toml", &workflow);
    files.retain(|(path, _)| *path != "agents/implementer/agent.md");
    files.push(("agents/implementer/agent.md", &agent));

    let outcome = check(&factory("keep-shared", &files));

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "workflows/implement.toml:4: step `implement`: a step whose agent shares its session cannot have `keep = true`: another task resumes that session in its own process\n"
        )
    );
}

#[test]
fn keep_with_attach_warns_without_a_terminal_people_can_type_into() {
    let workflow = WORKFLOW.replace(
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\nkeep = true\nattach = true\n",
    );
    let watch = "name = \"demo\"\n\n[runs]\nattach = \"bin/attach\"\n";
    let typing =
        "name = \"demo\"\n\n[runs]\nattach = \"bin/attach\"\n\n[serve]\nterminal = \"type\"\n";
    let outcome = |name: &str, settings: &str| {
        let mut files = with("workflows/implement.toml", &workflow);
        files.retain(|(path, _)| *path != "factory.toml");
        files.push(("factory.toml", settings));
        files.push(("bin/attach", "#!/bin/sh\nexit 0\n"));
        let dir = factory(name, &files);
        fs::set_permissions(dir.join("bin/attach"), fs::Permissions::from_mode(0o755)).unwrap();
        check(&dir)
    };

    let watched = outcome("keep-attach-watch", watch);
    let typed = outcome("keep-attach-type", typing);

    assert_eq!(
        (watched.code, watched.stderr.as_str()),
        (
            0,
            "warning: workflows/implement.toml:4: step `implement` has `keep = true` and `attach = true`, and `[serve] terminal` is not \"type\": no one can take the keyboard of its kept run, so people only watch it\n"
        )
    );
    assert_eq!((typed.code, typed.stderr.as_str()), (0, ""));
}
