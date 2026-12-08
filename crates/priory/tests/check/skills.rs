use super::*;

const SKILL: &str = "---\nname: release-notes\ndescription: Writes release notes from merged pull requests.\n---\nList each change in one line.\n";

#[test]
fn a_factory_with_skills_and_instructions_passes_and_counts_its_skills() {
    let mut files = valid();
    files.push(("skills/release-notes/SKILL.md", SKILL));
    files.push(("skills/release-notes/template.md", "## Changes\n"));
    files.push(("instructions.md", "Run the gate before every result.\n"));

    let outcome = check(&factory("skills-valid", &files));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner, 1 skill\n"
    );
}

#[test]
fn a_skill_without_a_description_fails_the_check_with_its_file_and_line() {
    let mut files = valid();
    files.push((
        "skills/release-notes/SKILL.md",
        "---\nname: release-notes\n---\nList each change.\n",
    ));

    let outcome = check(&factory("skill-no-description", &files));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert!(
        outcome.stderr.starts_with(
            "skills/release-notes/SKILL.md:1: a skill's frontmatter needs a `description`"
        ),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_skill_named_unlike_its_folder_fails_the_check() {
    let mut files = valid();
    files.push(("skills/notes/SKILL.md", SKILL));

    let outcome = check(&factory("skill-misnamed", &files));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert!(
        outcome.stderr.starts_with(
            "skills/notes/SKILL.md:1: `name` is `release-notes`, but the skill's folder is skills/notes"
        ),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_path_glob_the_hook_cannot_match_fails_the_check_on_its_paths_line() {
    let mut files = valid();
    files.push((
        "skills/changelog/SKILL.md",
        "---\nname: changelog\ndescription: Edits the changelog.\npaths:\n  - CHANGELOG.md\n  - \"docs/**/*.{md,txt}\"\n---\nOne line per change.\n",
    ));
    files.push((
        "memories/gate-cost.md",
        "+++\nname = \"gate-cost\"\ndescription = \"How long the gate takes.\"\npaths = \"crates/*/tests/?.rs\"\n+++\nFour minutes.\n",
    ));
    files.push((
        "skills/release-notes/SKILL.md",
        "---\nname: release-notes\ndescription: Writes release notes.\npaths: [\"/etc/*.md\", \"src/../x\"]\n---\nList each change.\n",
    ));
    files.push((
        "memories/release-day.md",
        "---\nname: release-day\ndescription: When releases go out.\npaths:\n  - \"src/a**/b\"\n  - \"[ab].rs\"\n  - \"{a,{b,c}}\"\n  - \"\"\n---\nTuesdays.\n",
    ));

    let outcome = check(&factory("paths-invalid", &files));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    for line in [
        "skills/release-notes/SKILL.md:4: the path glob `/etc/*.md` starts with /: a glob is relative to the repository root",
        "skills/release-notes/SKILL.md:4: the path glob `src/../x` has a `.` or `..` part",
        "memories/release-day.md:5: the path glob `src/a**/b` puts ** inside a part: ** stands alone between slashes",
        "memories/release-day.md:5: the path glob `[ab].rs` holds `[`: a glob takes *, **, ? and {a,b}",
        "memories/release-day.md:5: the path glob `{a,{b,c}}` nests braces or leaves one open",
        "memories/release-day.md:5: a path glob is empty",
    ] {
        assert!(
            outcome.stderr.contains(line),
            "{line} in {}",
            outcome.stderr
        );
    }
    assert_eq!(outcome.stderr.lines().count(), 6, "{}", outcome.stderr);
}

fn codex_with_instructions(name: &str, instructions: &str) -> Outcome {
    let mut files = valid();
    files[1] = (
        "agents/implementer/agent.md",
        "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\nMake the smallest correct change.\n",
    );
    files.push(("instructions.md", instructions));
    check(&factory(name, &files))
}

#[test]
fn a_codex_prompt_past_the_limit_fails_the_check_without_instructions_or_an_index() {
    let agent = format!(
        "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\n{}\n",
        "a".repeat(9000)
    );
    let mut files = valid();
    files[1] = ("agents/implementer/agent.md", &agent);

    let outcome = check(&factory("codex-prompt-long", &files));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        "agents/implementer/agent.md:3: a codex agent takes its own prompt on its command line, as `developer_instructions`: it is 9000 bytes, over the limit of 8192\n"
    );
}

#[test]
fn a_codex_prompt_at_the_limit_passes_since_no_separator_comes_without_instructions() {
    let agent = format!(
        "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\n{}\n",
        "a".repeat(8192)
    );
    let mut files = valid();
    files[1] = ("agents/implementer/agent.md", &agent);

    let outcome = check(&factory("codex-prompt-at-limit", &files));

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn instructions_past_the_codex_limit_fail_the_check_for_a_codex_agent_with_the_limit() {
    let long = "a".repeat(40 * 1024);

    let outcome = codex_with_instructions("codex-instructions-long", &long);

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert!(
        outcome.stderr.starts_with(
            "agents/implementer/agent.md:3: a codex agent takes instructions.md and its own prompt on its command line, as `developer_instructions`: together they are 40995 bytes, over the limit of 8192"
        ),
        "{}",
        outcome.stderr
    );
}

#[test]
fn instructions_within_the_codex_limit_pass_for_a_codex_agent() {
    let outcome = codex_with_instructions("codex-instructions-short", "Run the gate.\n");

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

const MEMORY: &str = "---\nname: release-day\ndescription: When releases go out.\n---\nReleases go out on Tuesdays, never on a Friday.\n";

#[test]
fn a_factory_with_memories_passes_and_counts_its_memories() {
    let mut files = valid();
    files.push(("memories/release-day.md", MEMORY));
    files.push((
        "memories/gate-cost.md",
        "+++\nname = \"gate-cost\"\ndescription = \"How long the gate takes.\"\n+++\nThe gate takes about four minutes.\n",
    ));

    let outcome = check(&factory("memories-valid", &files));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner, 2 memories\n"
    );
}

#[test]
fn a_memory_md_index_in_the_memories_folder_is_skipped_not_loaded_as_a_memory() {
    let mut files = valid();
    files.push(("memories/release-day.md", MEMORY));
    files.push((
        "memories/MEMORY.md",
        "# Memory index\n\n- [release-day](release-day.md): When releases go out.\n",
    ));

    let outcome = check(&factory("memories-index-file", &files));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner, 1 memory\n"
    );
}

/// The stderr of `priory check` on the valid factory with `files` added, which must fail.
fn memory_problems(name: &str, added: &[(&str, &str)]) -> String {
    let mut files = valid();
    files.extend_from_slice(added);
    let outcome = check(&factory(name, &files));
    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    outcome.stderr
}

#[test]
fn a_memory_without_a_description_fails_the_check_with_its_file_and_line() {
    let stderr = memory_problems(
        "memory-no-description",
        &[(
            "memories/release-day.md",
            "---\nname: release-day\n---\nTuesdays.\n",
        )],
    );

    assert!(
        stderr
            .starts_with("memories/release-day.md:1: a memory's frontmatter needs a `description`"),
        "{stderr}"
    );
}

#[test]
fn a_memory_named_unlike_its_file_fails_the_check_on_its_name_line() {
    let stderr = memory_problems("memory-misnamed", &[("memories/release.md", MEMORY)]);

    assert!(
        stderr.starts_with(
            "memories/release.md:2: `name` is `release-day`, but the memory's file is memories/release.md"
        ),
        "{stderr}"
    );
}

#[test]
fn a_memory_over_the_size_limit_fails_the_check_with_its_size() {
    let long = format!(
        "---\nname: release-day\ndescription: When releases go out.\n---\n{}\n",
        "Tuesdays. ".repeat(500)
    );

    let stderr = memory_problems("memory-long", &[("memories/release-day.md", &long)]);

    assert!(
        stderr.starts_with(&format!(
            "memories/release-day.md:1: a memory holds one fact in at most 4096 bytes: this file is {} bytes",
            long.len()
        )),
        "{stderr}"
    );
}

#[test]
fn a_file_in_memories_that_is_not_a_named_markdown_file_fails_the_check() {
    let stderr = memory_problems(
        "memory-bad-names",
        &[
            ("memories/Release_Day.md", MEMORY),
            ("memories/notes.txt", "Tuesdays.\n"),
            ("memories/old/release-day.md", MEMORY),
        ],
    );

    for line in [
        "memories/Release_Day.md:1: a memory's file is named <name>.md, with lowercase letters, digits and hyphens",
        "memories/notes.txt: memories/ holds only <name>.md files, one memory each",
        "memories/old: memories/ holds only <name>.md files, one memory each",
    ] {
        assert!(stderr.contains(line), "{line} in {stderr}");
    }
}

#[test]
fn the_memory_index_counts_toward_the_codex_limit() {
    let description = "d".repeat(3000);
    let memories: Vec<(String, String)> = ["one", "two", "three"]
        .map(|name| {
            (
                format!("memories/{name}.md"),
                format!("---\nname: {name}\ndescription: {description}\n---\nA fact.\n"),
            )
        })
        .into();
    let mut files: Vec<(&str, &str)> = valid();
    files[1] = (
        "agents/implementer/agent.md",
        "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\nMake the smallest correct change.\n",
    );
    files.extend(
        memories
            .iter()
            .map(|(file, text)| (file.as_str(), text.as_str())),
    );

    let outcome = check(&factory("codex-memory-index", &files));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert!(
        outcome.stderr.starts_with(
            "agents/implementer/agent.md:3: a codex agent takes the memory index and its own prompt on its command line"
        ),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_sentry_trigger_needs_the_sentry_webhook_and_a_supported_event_filter_and_key() {
    let good = "source = \"sentry\"\non = \"issue.created\"\nfilter = { project = \"api\", level = \"error\" }\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"issue.id\"\n";
    let wrong = "source = \"sentry\"\non = \"issue.resolved\"\nfilter = { team = \"x\" }\nworkflow = \"implement\"\nkey = \"issue.shortId\"\nbackfill = true\n";
    let hooked =
        "name = \"demo\"\n\n[serve]\n\n[webhooks.sentry]\nsecret_env = \"SENTRY_CLIENT_SECRET\"\n";
    let mut files = with("triggers/agent-label.toml", good);
    files.push(("triggers/wrong.toml", wrong));
    let unhooked = check(&factory("sentry-unhooked", &files));
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", hooked));
    let hooked = check(&factory("sentry-triggers", &files));
    files.retain(|(path, _)| *path != "triggers/wrong.toml");
    let ok = check(&factory("sentry-ok", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(hooked.code, 1);
    assert_eq!(
        hooked.stderr,
        "triggers/wrong.toml:6: only a GitHub, Linear or Slack trigger has `backfill`\n\
         triggers/wrong.toml:2: a `sentry` trigger handles `issue.created`, not `issue.resolved`\n\
         triggers/wrong.toml:3: a `sentry` trigger filters on `project` or `level`\n\
         triggers/wrong.toml:5: a Sentry trigger's `key` is `issue.id`\n"
    );
    assert_eq!(unhooked.code, 1);
    assert!(
        unhooked.stderr.contains(
            "triggers/agent-label.toml:1: a `sentry` trigger needs `[webhooks.sentry]` in factory.toml: Sentry events arrive only by webhook\n"
        ),
        "{}",
        unhooked.stderr
    );
}

#[test]
fn a_cloudwatch_trigger_needs_the_cloudwatch_webhook_and_a_supported_event_filter_and_key() {
    let good = "source = \"cloudwatch\"\non = \"alarm.state_changed\"\nfilter = { name = \"ServerCpuTooHigh\", state = \"ALARM\", previous_state = \"OK\" }\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"alarm.arn\"\n";
    let wrong = "source = \"cloudwatch\"\non = \"alarm.created\"\nfilter = { region = \"us-east-1\" }\nworkflow = \"implement\"\nkey = \"alarm.name\"\nbackfill = true\n";
    let hooked = "name = \"demo\"\n\n[serve]\n\n[webhooks.cloudwatch]\nsecret_env = \"CLOUDWATCH_WEBHOOK_SECRET\"\n";
    let mut files = with("triggers/alarms.toml", good);
    files.push(("triggers/wrong.toml", wrong));
    let unhooked = check(&factory("cloudwatch-unhooked", &files));
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", hooked));
    let hooked = check(&factory("cloudwatch-triggers", &files));
    files.retain(|(path, _)| *path != "triggers/wrong.toml");
    let ok = check(&factory("cloudwatch-ok", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(hooked.code, 1);
    assert_eq!(
        hooked.stderr,
        "triggers/wrong.toml:6: only a GitHub, Linear or Slack trigger has `backfill`\n\
         triggers/wrong.toml:2: a `cloudwatch` trigger handles `alarm.state_changed`, not `alarm.created`\n\
         triggers/wrong.toml:3: a `cloudwatch` trigger filters on `name` or `state` or `previous_state`\n\
         triggers/wrong.toml:5: a CloudWatch trigger's `key` is `alarm.arn`\n"
    );
    assert_eq!(unhooked.code, 1);
    assert!(
        unhooked.stderr.contains(
            "triggers/alarms.toml:1: a `cloudwatch` trigger needs `[webhooks.cloudwatch]` in factory.toml: CloudWatch alarm state changes arrive only by webhook\n"
        ),
        "{}",
        unhooked.stderr
    );
}

#[test]
fn a_honeycomb_trigger_needs_the_honeycomb_webhook_and_a_supported_event_filter_and_key() {
    let good = "source = \"honeycomb\"\non = \"trigger.fired\"\nfilter = { environment = \"production\", trigger = \"JwwZxfcP5kH\" }\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"trigger.id\"\n";
    let wrong = "source = \"honeycomb\"\non = \"slo.burn_alert\"\nfilter = { dataset = \"x\" }\nworkflow = \"implement\"\nkey = \"alert.id\"\nbackfill = true\n";
    let hooked = "name = \"demo\"\n\n[serve]\n\n[webhooks.honeycomb]\nsecret_env = \"HONEYCOMB_WEBHOOK_SECRET\"\n";
    let mut files = with("triggers/agent-label.toml", good);
    files.push(("triggers/wrong.toml", wrong));
    let unhooked = check(&factory("honeycomb-unhooked", &files));
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", hooked));
    let hooked = check(&factory("honeycomb-triggers", &files));
    files.retain(|(path, _)| *path != "triggers/wrong.toml");
    let ok = check(&factory("honeycomb-ok", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(hooked.code, 1);
    assert_eq!(
        hooked.stderr,
        "triggers/wrong.toml:6: only a GitHub, Linear or Slack trigger has `backfill`\n\
         triggers/wrong.toml:2: a `honeycomb` trigger handles `trigger.fired`, not `slo.burn_alert`\n\
         triggers/wrong.toml:3: a `honeycomb` trigger filters on `environment` or `trigger`\n\
         triggers/wrong.toml:5: a Honeycomb trigger's `key` is `trigger.id`\n"
    );
    assert_eq!(unhooked.code, 1);
    assert!(
        unhooked.stderr.contains(
            "triggers/agent-label.toml:1: a `honeycomb` trigger needs `[webhooks.honeycomb]` in factory.toml: Honeycomb alerts arrive only by webhook\n"
        ),
        "{}",
        unhooked.stderr
    );
}

#[test]
fn a_figma_trigger_needs_the_figma_webhook_and_a_supported_event_filter_and_key() {
    let good = "source = \"figma\"\non = \"file.comment_created\"\nfilter = { file = \"zH44k2FUM629Fa4EMShiHL\" }\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"file.key\"\n";
    let wrong = "source = \"figma\"\non = \"file.updated\"\nfilter = { author = \"x\" }\nworkflow = \"implement\"\nkey = \"comment.id\"\nbackfill = true\n";
    let hooked =
        "name = \"demo\"\n\n[serve]\n\n[webhooks.figma]\nsecret_env = \"FIGMA_WEBHOOK_PASSCODE\"\n";
    let mut files = with("triggers/comments.toml", good);
    files.push(("triggers/wrong.toml", wrong));
    let unhooked = check(&factory("figma-unhooked", &files));
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", hooked));
    let hooked = check(&factory("figma-triggers", &files));
    files.retain(|(path, _)| *path != "triggers/wrong.toml");
    let ok = check(&factory("figma-ok", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(hooked.code, 1);
    assert_eq!(
        hooked.stderr,
        "triggers/wrong.toml:6: only a GitHub, Linear or Slack trigger has `backfill`\n\
         triggers/wrong.toml:2: a `figma` trigger handles `file.comment_created`, not `file.updated`\n\
         triggers/wrong.toml:3: a `figma` trigger filters on `file`\n\
         triggers/wrong.toml:5: a Figma trigger's `key` is `file.key`\n"
    );
    assert_eq!(unhooked.code, 1);
    assert!(
        unhooked.stderr.contains(
            "triggers/comments.toml:1: a `figma` trigger needs `[webhooks.figma]` in factory.toml: Figma comments arrive only by webhook\n"
        ),
        "{}",
        unhooked.stderr
    );
}

#[test]
fn an_intercom_trigger_needs_the_intercom_webhook_and_takes_no_filter() {
    let good = "source = \"intercom\"\non = \"conversation.created\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"conversation.id\"\n";
    let wrong = "source = \"intercom\"\non = \"conversation.replied\"\nfilter = { workspace = \"x\" }\nworkflow = \"implement\"\nkey = \"contact.id\"\nbackfill = true\n";
    let hooked = "name = \"demo\"\n\n[serve]\n\n[webhooks.intercom]\nworkspace = \"a86dr8yl\"\n";
    let mut files = with("triggers/agent-label.toml", good);
    files.push(("triggers/wrong.toml", wrong));
    let unhooked = check(&factory("intercom-unhooked", &files));
    files.retain(|(path, _)| *path != "factory.toml");
    files.push(("factory.toml", hooked));
    let hooked = check(&factory("intercom-triggers", &files));
    files.retain(|(path, _)| *path != "triggers/wrong.toml");
    let ok = check(&factory("intercom-ok", &files));
    files.retain(|(path, _)| *path != "factory.toml");
    files.push((
        "factory.toml",
        "name = \"demo\"\n\n[serve]\n\n[webhooks.intercom]\n",
    ));
    let nameless = check(&factory("intercom-nameless", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(hooked.code, 1);
    assert_eq!(
        hooked.stderr,
        "triggers/wrong.toml:6: only a GitHub, Linear or Slack trigger has `backfill`\n\
         triggers/wrong.toml:2: an `intercom` trigger handles `conversation.created`, not `conversation.replied`\n\
         triggers/wrong.toml:3: an `intercom` trigger takes no `filter`\n\
         triggers/wrong.toml:5: an Intercom trigger's `key` is `conversation.id`\n"
    );
    assert_eq!(unhooked.code, 1);
    assert!(
        unhooked.stderr.contains(
            "triggers/agent-label.toml:1: an `intercom` trigger needs `[webhooks.intercom]` in factory.toml: Intercom conversations arrive only by webhook\n"
        ),
        "{}",
        unhooked.stderr
    );
    assert_ne!(nameless.code, 0);
    assert!(
        nameless.stderr.contains("missing field `workspace`"),
        "{}",
        nameless.stderr
    );
}

#[test]
fn the_skill_index_counts_toward_the_codex_limit() {
    let description = "d".repeat(3000);
    let skills: Vec<(String, String)> = ["one", "two", "three"]
        .map(|name| {
            (
                format!("skills/{name}/SKILL.md"),
                format!("---\nname: {name}\ndescription: {description}\n---\nDo it.\n"),
            )
        })
        .into();
    let mut files: Vec<(&str, &str)> = valid();
    files[1] = (
        "agents/implementer/agent.md",
        "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\nMake the smallest correct change.\n",
    );
    files.extend(
        skills
            .iter()
            .map(|(file, text)| (file.as_str(), text.as_str())),
    );

    let outcome = check(&factory("codex-skill-index", &files));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert!(
        outcome.stderr.starts_with(
            "agents/implementer/agent.md:3: a codex agent takes the skill index and its own prompt on its command line"
        ),
        "{}",
        outcome.stderr
    );
}

/// A factory with the skills `a`, `b` and `review_notes`, `a` described in `size` bytes, and with
/// `[kit]` when `kit` holds, whose implementer runs on `harness` with the frontmatter line `line`.
fn with_named_skills(name: &str, harness: &str, line: &str, size: usize, kit: bool) -> Outcome {
    let skills: Vec<(String, String)> = [("a", size), ("b", 1500), ("review_notes", 1500)]
        .map(|(skill, size)| {
            let description = "d".repeat(size);
            (
                format!("skills/{skill}/SKILL.md"),
                format!("---\nname: {skill}\ndescription: {description}\n---\nDo it.\n"),
            )
        })
        .into();
    let agent = format!(
        "+++\ndescription = \"Implements one task.\"\nharness = \"{harness}\"\n{line}\n+++\nMake the smallest correct change.\n"
    );
    let toml = "name = \"demo\"\n\n[kit]\nrepo = \"git@github.com:owner/abbey.git\"\n";
    let mut files: Vec<(&str, &str)> = valid();
    files[1] = ("agents/implementer/agent.md", &agent);
    if kit {
        files[0] = ("factory.toml", toml);
    }
    files.extend(
        skills
            .iter()
            .map(|(file, text)| (file.as_str(), text.as_str())),
    );
    check(&factory(name, &files))
}

#[test]
fn a_skills_list_naming_no_skill_of_a_factory_without_a_kit_fails_the_check_with_the_factorys_skills()
 {
    let line = "skills = [\"a\", \"review-coments\"]";

    let outcome = with_named_skills("skills-unknown", "claude-code", line, 10, false);
    let kit = with_named_skills("skills-unknown-kit", "claude-code", line, 10, true);

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "agents/implementer/agent.md:4: `skills` names `review-coments`, which is not a skill of this factory: a, b, review_notes\n"
    );
    assert_eq!(
        (kit.code, kit.stderr.as_str()),
        (0, ""),
        "the kit may hold it"
    );
}

#[test]
fn a_skills_list_with_a_name_twice_or_an_empty_name_fails_the_check() {
    let twice = with_named_skills(
        "skills-twice",
        "claude-code",
        "skills = [\"a\", \"a\"]",
        10,
        true,
    );
    let empty = with_named_skills("skills-empty", "claude-code", "skills = [\"\"]", 10, true);
    let underscore = with_named_skills(
        "skills-underscore",
        "claude-code",
        "skills = [\"review_notes\"]",
        10,
        false,
    );
    let none = with_named_skills("skills-none", "claude-code", "skills = []", 10, false);

    assert_eq!(twice.code, 1);
    assert_eq!(
        twice.stderr,
        "agents/implementer/agent.md:4: `skills` names `a` twice\n"
    );
    assert_eq!(empty.code, 1);
    assert_eq!(
        empty.stderr,
        "agents/implementer/agent.md:4: `skills` holds an empty name\n"
    );
    assert_eq!((underscore.code, underscore.stderr.as_str()), (0, ""));
    assert_eq!((none.code, none.stderr.as_str()), (0, ""));
}

#[test]
fn a_codex_agent_counts_only_the_skills_it_names_toward_its_limit() {
    let every = with_named_skills("skills-codex-every", "codex", "", 6000, false);
    let named = with_named_skills(
        "skills-codex-named",
        "codex",
        "skills = [\"b\", \"review_notes\"]",
        6000,
        false,
    );

    assert_eq!(every.code, 1, "{}", every.stderr);
    assert!(
        every.stderr.starts_with(
            "agents/implementer/agent.md:3: a codex agent takes the skill index and its own prompt on its command line, as `developer_instructions`: together they are"
        ),
        "{}",
        every.stderr
    );
    assert_eq!((named.code, named.stderr.as_str()), (0, ""));
}

#[test]
fn a_codex_agent_whose_own_prompt_passes_the_limit_fails_the_check_without_instructions_or_skills()
{
    let mut files = valid();
    let agent = format!(
        "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\nskills = []\n+++\n{}\n",
        "a".repeat(9000)
    );
    files[1] = ("agents/implementer/agent.md", &agent);
    files.push(("skills/release-notes/SKILL.md", SKILL));

    let outcome = check(&factory("codex-skills-none-prompt-long", &files));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        "agents/implementer/agent.md:3: a codex agent takes its own prompt on its command line, as `developer_instructions`: it is 9000 bytes, over the limit of 8192\n"
    );
}

#[test]
fn a_kit_takes_a_repository_and_paths_inside_it() {
    let toml = "name = \"demo\"\n\n[kit]\nrepo = \"git@github.com:owner/abbey.git\"\nref = \"main\"\ninstructions = \"claude/CLAUDE.md\"\nindex = \"claude/MEMORY.md\"\nevery = \"10m\"\n";

    let outcome = check(&factory("kit-valid", &with("factory.toml", toml)));

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn a_kit_path_that_leaves_the_repository_or_a_ref_git_reads_as_an_option_fails_the_check() {
    let toml = "name = \"demo\"\n\n[kit]\nrepo = \"../abbey\"\nref = \"--upload-pack=touch\"\nskills = \"../skills\"\nmemories = \"/etc\"\n";

    let outcome = check(&factory("kit-leaves", &with("factory.toml", toml)));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:3: `[kit]` `ref` is `--upload-pack=touch`: it cannot start with `-`\n\
         factory.toml:3: `[kit]` `skills` is `../skills`: a kit path is relative and stays inside the repository\n\
         factory.toml:3: `[kit]` `memories` is `/etc`: a kit path is relative and stays inside the repository\n"
    );
}

#[test]
fn an_index_in_the_memories_folder_under_another_name_or_beside_memories_fails_the_check() {
    let toml = "name = \"demo\"\n\n[kit]\nrepo = \"abbey\"\nindex = \"claude/MEMORY.md\"\n\n[memories]\nrepo = \"scriptorium\"\npath = \"facts\"\nindex = \"facts/index.md\"\n";

    let outcome = check(&factory("index-misplaced", &with("factory.toml", toml)));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:3: `[kit]` `index` is unused beside `[memories]`, where the pull request goes: set `[memories]` `index`\n\
         factory.toml:7: `[memories]` `index` is `facts/index.md`, in the memories folder: name it `MEMORY.md`, the one file that folder skips\n"
    );
    let fine = "name = \"demo\"\n\n[memories]\nrepo = \"scriptorium\"\npath = \"facts\"\nindex = \"facts/MEMORY.md\"\n";
    let outcome = check(&factory("index-in-folder", &with("factory.toml", fine)));
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn an_index_that_names_the_kits_instructions_or_a_file_under_its_skills_fails_the_check() {
    for (name, toml, line) in [
        (
            "index-instructions",
            "name = \"demo\"\n\n[kit]\nrepo = \"abbey\"\ninstructions = \"claude/CLAUDE.md\"\nindex = \"claude/CLAUDE.md\"\n",
            "factory.toml:3: `[kit]` `index` is `claude/CLAUDE.md`, the kit's instructions file, which runs read: name another file\n",
        ),
        (
            "index-default-instructions",
            "name = \"demo\"\n\n[kit]\nrepo = \"abbey\"\nindex = \"instructions.md\"\n",
            "factory.toml:3: `[kit]` `index` is `instructions.md`, the kit's instructions file, which runs read: name another file\n",
        ),
        (
            "index-skills",
            "name = \"demo\"\n\n[kit]\nrepo = \"abbey\"\nskills = \"claude/skills/\"\nindex = \"claude/skills/notes/MEMORY.md\"\n",
            "factory.toml:3: `[kit]` `index` is `claude/skills/notes/MEMORY.md`, in the kit's skills folder, which runs read: name a file outside it\n",
        ),
        (
            "index-skills-memories",
            "name = \"demo\"\n\n[kit]\nrepo = \"abbey\"\n\n[memories]\nrepo = \"abbey\"\npath = \"facts\"\nindex = \"skills/MEMORY.md\"\n",
            "factory.toml:6: `[memories]` `index` is `skills/MEMORY.md`, in the kit's skills folder, which runs read: name a file outside it\n",
        ),
    ] {
        let outcome = check(&factory(name, &with("factory.toml", toml)));

        assert_eq!(outcome.code, 1, "{name}");
        assert_eq!(outcome.stderr, line, "{name}");
    }
    let fine = "name = \"demo\"\n\n[kit]\nrepo = \"abbey\"\n\n[memories]\nrepo = \"scriptorium\"\npath = \"facts\"\nindex = \"skills/MEMORY.md\"\n";
    let outcome = check(&factory("index-other-repo", &with("factory.toml", fine)));
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn a_memories_repository_takes_a_repository_and_a_path_inside_it() {
    let toml = "name = \"demo\"\n\n[memories]\nrepo = \"git@github.com:owner/scriptorium.git\"\nref = \"main\"\npath = \"facts\"\nevery = \"10m\"\n";

    let outcome = check(&factory("memories-repo-valid", &with("factory.toml", toml)));

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn a_memories_path_that_leaves_the_repository_or_a_ref_git_reads_as_an_option_fails_the_check() {
    let toml = "name = \"demo\"\n\n[memories]\nrepo = \"-oProxyCommand=x\"\nref = \"\"\npath = \"../facts\"\n";

    let outcome = check(&factory(
        "memories-repo-leaves",
        &with("factory.toml", toml),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:3: `[memories]` `repo` is `-oProxyCommand=x`: it cannot start with `-`\n\
         factory.toml:3: `[memories]` `ref` is empty\n\
         factory.toml:3: `[memories]` `path` is `../facts`: a memories path is relative and stays inside the repository\n"
    );
}

#[test]
fn an_open_memories_pr_step_needs_a_kit() {
    let mut files = valid();
    files.push(("workflows/memories.toml", MEMORIES_WORKFLOW));
    let without = check(&factory("memories-pr-no-kit", &files));
    let toml =
        "name = \"demo\"\n\n[kit]\nrepo = \"git@github.com:owner/abbey.git\"\nref = \"main\"\n";
    let mut files: Vec<_> = files
        .into_iter()
        .filter(|(file, _)| *file != "factory.toml")
        .collect();
    files.push(("factory.toml", toml));
    let with_kit = check(&factory("memories-pr-kit", &files));

    assert_eq!(without.code, 1);
    assert_eq!(
        without.stderr,
        "workflows/memories.toml:3: step `open`: an `open-memories-pr` action writes to the memories repository or the kit, so factory.toml needs a `[memories]` or a `[kit]`\n"
    );
    assert_eq!(with_kit.code, 0, "{}", with_kit.stderr);
}
