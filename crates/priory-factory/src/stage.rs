//! Which of the four stages a workflow step belongs to: its `stage` key, or the rule.

use crate::factory::{Decider, Effect, Factory, Step, Workflow};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;

/// A step's place in a task's life: `plan`, `build`, `review` or `land`.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    Plan,
    Build,
    Review,
    Land,
}

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Plan, Stage::Build, Stage::Review, Stage::Land];

    pub fn name(self) -> &'static str {
        match self {
            Stage::Plan => "plan",
            Stage::Build => "build",
            Stage::Review => "review",
            Stage::Land => "land",
        }
    }
}

/// What gave a step its stage: its `stage` key or the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Key,
    Rule,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Key => "key",
            Source::Rule => "rule",
        }
    }
}

/// The stage of each step of a factory's workflows, by workflow name and step id.
#[derive(Debug, Default, Clone)]
pub struct Stages(BTreeMap<(String, String), Stage>);

impl Stages {
    pub fn of(factory: &Factory) -> Stages {
        Stages(
            factory
                .workflows
                .iter()
                .flat_map(|(name, workflow)| {
                    let workflow = &workflow.value;
                    workflow
                        .steps
                        .iter()
                        .map(move |step| ((name.clone(), step.id.clone()), stage(workflow, step).0))
                })
                .collect(),
        )
    }

    /// The stage of step `step` of workflow `workflow`; none for `done`, `stop` or a step the
    /// factory no longer has.
    pub fn get(&self, workflow: &str, step: &str) -> Option<Stage> {
        self.0.get(&(workflow.to_owned(), step.to_owned())).copied()
    }
}

/// The stage of `step` in `workflow`: its `stage` key, else the first rule that matches. An
/// irreversible step is Land. A step no other write can come before is Plan when a person decides
/// it or it only reads. A reversible model or code step is Build. Every other step is Review.
pub fn stage(workflow: &Workflow, step: &Step) -> (Stage, Source) {
    if let Some(stage) = step.stage {
        return (stage, Source::Key);
    }
    let stage = match (&step.effect, &step.decides) {
        (Effect::Irreversible, _) => Stage::Land,
        (Effect::Read | Effect::None, _) | (_, Decider::Human)
            if !write_can_come_before(workflow, step) =>
        {
            Stage::Plan
        }
        (Effect::Reversible, Decider::Model | Decider::Code) => Stage::Build,
        _ => Stage::Review,
    };
    (stage, Source::Rule)
}

/// Whether a reversible or irreversible step other than `step` reaches it through `next` edges.
fn write_can_come_before(workflow: &Workflow, step: &Step) -> bool {
    let steps: BTreeMap<&str, &Step> = workflow
        .steps
        .iter()
        .map(|step| (step.id.as_str(), step))
        .collect();
    workflow
        .steps
        .iter()
        .filter(|write| write.id != step.id)
        .filter(|write| matches!(write.effect, Effect::Reversible | Effect::Irreversible))
        .any(|write| {
            crate::rules::reachable(&steps, &write.id, |_| false).contains(step.id.as_str())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn stages(text: &str) -> Vec<(String, &'static str)> {
        let workflow: Workflow = toml::from_str(text).unwrap();
        workflow
            .steps
            .iter()
            .map(|step| (step.id.clone(), stage(&workflow, step).0.name()))
            .collect()
    }

    fn named(pairs: &[(&str, &'static str)]) -> Vec<(String, &'static str)> {
        pairs
            .iter()
            .map(|(id, stage)| ((*id).to_owned(), *stage))
            .collect()
    }

    #[test]
    fn the_example_workflows_hold_18_plan_20_build_12_review_and_15_land_steps() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut counts = BTreeMap::new();
        let mut workflows = 0;
        for entry in std::fs::read_dir(&examples).unwrap() {
            let dir = entry.unwrap().path();
            if !dir.join("workflows").is_dir() {
                continue;
            }
            let (factory, _) = crate::factory::load(&dir);
            for workflow in factory.workflows.values() {
                if !workflow
                    .file
                    .parent()
                    .is_some_and(|dir| dir.ends_with("workflows"))
                {
                    continue;
                }
                workflows += 1;
                for step in &workflow.value.steps {
                    *counts.entry(stage(&workflow.value, step).0).or_insert(0) += 1;
                }
            }
        }

        assert_eq!(workflows, 23);
        assert_eq!(
            counts,
            BTreeMap::from([
                (Stage::Plan, 18),
                (Stage::Build, 20),
                (Stage::Review, 12),
                (Stage::Land, 15)
            ])
        );
    }

    const LOOP: &str = r#"start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "a"
prompt = "Implement."
effect = "reversible"
next = { passed = "check", again = "implement" }

[[steps]]
id = "check"
decides = "model"
agent = "a"
prompt = "Check."
effect = "read"
next = { failed = "implement", passed = "done" }
"#;

    #[test]
    fn a_read_after_a_write_in_a_loop_is_review_and_the_write_does_not_come_before_itself() {
        assert_eq!(
            stages(LOOP),
            named(&[("implement", "build"), ("check", "review")])
        );
    }

    #[test]
    fn a_human_step_reachable_only_from_itself_stays_plan() {
        let text = r#"start = "ask"

[[steps]]
id = "ask"
decides = "human"
effect = "reversible"
options = ["again", "go"]
next = { again = "ask", go = "done" }
"#;

        assert_eq!(stages(text), named(&[("ask", "plan")]));
    }

    #[test]
    fn a_read_on_the_branch_no_write_reaches_stays_plan() {
        let text = r#"start = "triage"

[[steps]]
id = "triage"
decides = "model"
agent = "a"
prompt = "Triage."
effect = "read"
next = { fix = "fix", explain = "explain" }

[[steps]]
id = "fix"
decides = "model"
agent = "a"
prompt = "Fix."
effect = "reversible"
next = { passed = "look" }

[[steps]]
id = "look"
decides = "model"
agent = "a"
prompt = "Look."
effect = "read"
next = { passed = "done" }

[[steps]]
id = "explain"
decides = "model"
agent = "a"
prompt = "Explain."
effect = "read"
next = { passed = "done" }
"#;

        assert_eq!(
            stages(text),
            named(&[
                ("triage", "plan"),
                ("fix", "build"),
                ("look", "review"),
                ("explain", "plan")
            ])
        );
    }

    #[test]
    fn a_stage_key_wins_over_the_rule() {
        let workflow: Workflow = toml::from_str(
            &LOOP.replace("effect = \"read\"", "effect = \"read\"\nstage = \"land\""),
        )
        .unwrap();

        assert_eq!(
            stage(&workflow, &workflow.steps[1]),
            (Stage::Land, Source::Key)
        );
        assert_eq!(
            stage(&workflow, &workflow.steps[0]),
            (Stage::Build, Source::Rule)
        );
    }

    #[test]
    fn an_unknown_stage_is_refused_at_its_line() {
        let text = LOOP.replace("effect = \"read\"", "effect = \"read\"\nstage = \"ship\"");
        let error = toml::from_str::<Workflow>(&text).unwrap_err();
        let line = text
            .lines()
            .position(|line| line.starts_with("stage"))
            .unwrap()
            + 1;

        assert_eq!(
            error.span().map(|span| text[..span.start].lines().count()),
            Some(line)
        );
        assert!(
            error.message().contains("unknown variant `ship`"),
            "{error}"
        );
    }
}
