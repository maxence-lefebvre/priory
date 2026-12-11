//! `keep-busy.toml`: the pools a picker takes items from while the factory has headroom. See
//! `docs/reference/keep-busy.md`.

use crate::factory::{Factory, Intervention, Loaded, Problem};
use crate::warning::{Acknowledgement, Warning, WarningCode};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::time::Duration;

/// How long a pool's item waits after its task failed, when the pool sets no `cooldown`.
const COOLDOWN: Duration = Duration::from_secs(7 * 24 * 3600);

/// How long an item waits after its issue was created or last changed, when the pool sets no
/// `settle`.
const SETTLE: Duration = Duration::from_secs(30 * 60);

/// The shortest `cooldown` `priory check` accepts.
const MIN_COOLDOWN: Duration = Duration::from_secs(3600);

/// `keep-busy.toml`: the pools in the person's order, and how many picked tasks may wait to start.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "keep-busy")]
pub struct KeepBusy {
    /// The most picked tasks that have not started yet; 1 when unset.
    #[serde(default = "one")]
    #[schemars(range(min = 1))]
    pub depth: NonZeroU32,
    /// The pools, in the order the picker walks them.
    #[serde(default)]
    pub pools: Vec<Pool>,
    /// Where an item's zone comes from, and how each zone's task runs.
    #[serde(default)]
    pub zones: Zones,
}

/// `[zones]`: where an item's zone comes from, and how the picked task of each zone runs. Red has
/// no table: a red item is never picked.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Zones {
    /// Whether the zone is a label with `prefix` or the value of the issue's `field`.
    #[serde(default)]
    pub from: ZoneFrom,
    /// The prefix of a zone label; `zone:` when unset. With `from = "label"` only.
    pub prefix: Option<String>,
    /// The issue field whose value names the zone. With `from = "field"` only.
    pub field: Option<String>,
    /// How a green item's task runs, and whose green label it trusts. Without it, a green item is
    /// never picked.
    pub green: Option<GreenRule>,
    /// How a yellow item's task runs; `intervention = "plan"` when unset.
    pub yellow: Option<ZoneRule>,
}

/// Where an item's zone comes from.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ZoneFrom {
    #[default]
    Label,
    Field,
}

/// `[zones.green]` or `[zones.yellow]`: how the picked task of a zone runs.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoneRule {
    /// Who answers the task's asks; `hands-off` for green and `plan` for yellow when unset.
    pub intervention: Option<Intervention>,
    /// The workflow of the task; the pool trigger's when unset.
    pub workflow: Option<String>,
}

/// `[zones.green]`: how a green item's task runs, and whose green label the picker trusts.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GreenRule {
    /// Who answers the task's asks; `hands-off` when unset.
    pub intervention: Option<Intervention>,
    /// The workflow of the task; the pool trigger's when unset.
    pub workflow: Option<String>,
    /// Whose green label makes an item green: `person`, a person other than the factory's own
    /// login, or `any` setter, read from nowhere; `person` when unset.
    #[serde(default)]
    pub trust: Trust,
    /// The warnings of `priory check` about this table the factory keeps on purpose: each code,
    /// such as `green-trusts-any`, with the reason. A plain check prints none of them.
    #[serde(default)]
    #[schemars(schema_with = "acknowledge_schema")]
    pub acknowledge: BTreeMap<String, String>,
}

/// Lists the codes `[zones.green]` may acknowledge and refuses an empty reason, so an editor
/// flags a typo.
fn acknowledge_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let codes: Vec<&str> = GREEN_CODES.iter().map(|code| code.as_str()).collect();
    schemars::json_schema!({
        "type": "object",
        "propertyNames": { "enum": codes },
        "additionalProperties": { "type": "string", "minLength": 1 },
    })
}

/// The warning codes `[zones.green]` may acknowledge.
const GREEN_CODES: [WarningCode; 1] = [WarningCode::GreenTrustsAny];

/// Whose green label the picker trusts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Trust {
    /// A person other than the factory's own login, as the issue's history says.
    #[default]
    Person,
    /// Any setter: the picker reads no history.
    Any,
}

impl Trust {
    pub fn as_str(self) -> &'static str {
        match self {
            Trust::Person => "person",
            Trust::Any => "any",
        }
    }
}

/// How the picked task of a zone runs, defaults applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run<'a> {
    pub intervention: Intervention,
    pub workflow: Option<&'a str>,
}

impl Zones {
    /// The zone of an issue with `labels`, whose field `field` holds `value`.
    pub fn of<'a>(
        &self,
        labels: impl IntoIterator<Item = &'a str>,
        value: impl FnOnce(&str) -> Option<&'a str>,
    ) -> Zone {
        match (self.from, &self.field) {
            (ZoneFrom::Field, Some(field)) => Zone::named(value(field)),
            (ZoneFrom::Field, None) => Zone::Red,
            (ZoneFrom::Label, _) => Zone::of(labels, self.prefix()),
        }
    }

    /// The prefix of a zone label.
    pub fn prefix(&self) -> &str {
        self.prefix.as_deref().unwrap_or("zone:")
    }

    /// How the picked task of `zone` runs; none for a zone that is never picked.
    pub fn run(&self, zone: Zone) -> Option<Run<'_>> {
        let (intervention, workflow, default) = match zone {
            Zone::Green => {
                let rule = self.green.as_ref()?;
                (rule.intervention, &rule.workflow, Intervention::HandsOff)
            }
            Zone::Yellow => {
                let rule = self.yellow.as_ref().unwrap_or(&NO_RULE);
                (rule.intervention, &rule.workflow, Intervention::Plan)
            }
            Zone::Red => return None,
        };
        Some(Run {
            intervention: intervention.unwrap_or(default),
            workflow: workflow.as_deref(),
        })
    }

    /// Whose green label the picker trusts; none while green is never picked.
    pub fn green_trust(&self) -> Option<Trust> {
        Some(self.green.as_ref()?.trust)
    }

    fn workflows(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let green = self
            .green
            .as_ref()
            .and_then(|rule| rule.workflow.as_deref());
        let yellow = self
            .yellow
            .as_ref()
            .and_then(|rule| rule.workflow.as_deref());
        [("green", green), ("yellow", yellow)]
            .into_iter()
            .filter_map(|(name, workflow)| Some((name, workflow?)))
    }
}

const NO_RULE: ZoneRule = ZoneRule {
    intervention: None,
    workflow: None,
};

fn one() -> NonZeroU32 {
    NonZeroU32::MIN
}

/// `[[pools]]`: one named, ordered list of items that a trigger with `pool` fills.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pool {
    /// The name a trigger's `pool` gives.
    pub name: String,
    /// The band of the tasks the picker requests from it; `later` when unset.
    pub band: Option<String>,
    /// The one runner that fills and picks it. Without it, in a factory of several runners, every
    /// runner fills it and picks from it, and the first pick of an item in the log wins.
    pub runner: Option<String>,
    /// The pool's part of recent picks, relative to the other weights, 1 to 10: the weighted pools
    /// split the last 20 picks of the weighted pools the runner picks in proportion to their
    /// weights. Without it, the pool waits for the pools above it.
    #[schemars(range(min = 1, max = 10))]
    pub weight: Option<u32>,
    /// The key `weight` replaced, read only so that `check` names `weight` when it refuses it.
    #[serde(default)]
    #[schemars(skip)]
    pub share: Option<serde::de::IgnoredAny>,
    /// How long an item waits after a task with its key failed; 7 days when unset, 1 hour at least.
    #[serde(default, deserialize_with = "crate::factory::duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub cooldown: Option<Duration>,
    /// How long an item waits after its issue was created or last changed, so that a person who
    /// just filed or started it can finish; 30 minutes when unset.
    #[serde(default, deserialize_with = "crate::factory::duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub settle: Option<Duration>,
}

impl Pool {
    /// The band of its picked tasks.
    pub fn band(&self) -> &str {
        self.band.as_deref().unwrap_or("later")
    }

    /// How long an item waits after a task with its key failed.
    pub fn cooldown(&self) -> Duration {
        self.cooldown.unwrap_or(COOLDOWN)
    }

    /// How long an item waits after its issue was created or last changed.
    pub fn settle(&self) -> Duration {
        self.settle.unwrap_or(SETTLE)
    }
}

/// How far an agent may take an item without a person, as the person sorted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Green,
    Yellow,
    Red,
}

impl Zone {
    pub fn as_str(self) -> &'static str {
        match self {
            Zone::Green => "green",
            Zone::Yellow => "yellow",
            Zone::Red => "red",
        }
    }

    /// The zone the labels `<prefix>green`, `<prefix>yellow` or `<prefix>red` give. An item with no
    /// zone, two zones or an unknown zone is red.
    pub fn of<'a>(labels: impl IntoIterator<Item = &'a str>, prefix: &str) -> Zone {
        let mut zones = labels
            .into_iter()
            .filter_map(|label| label.strip_prefix(prefix))
            .collect::<BTreeSet<_>>()
            .into_iter();
        match (zones.next(), zones.next()) {
            (zone, None) => Zone::named(zone),
            _ => Zone::Red,
        }
    }

    /// The zone `green` or `yellow` names; anything else is red.
    pub fn named(name: Option<&str>) -> Zone {
        match name {
            Some("green") => Zone::Green,
            Some("yellow") => Zone::Yellow,
            _ => Zone::Red,
        }
    }
}

/// What `priory check` refuses in `keep-busy.toml` and the triggers that name its pools.
pub fn check(factory: &Factory) -> Vec<Problem> {
    let mut problems = Vec::new();
    let names = pool_names(factory);
    for (name, trigger) in &factory.triggers {
        let Some(pool) = &trigger.value.pool else {
            continue;
        };
        if !names.contains(pool.as_str()) {
            problems.push(problem(
                trigger,
                trigger.lines.field("pool"),
                format!("`pool` names `{pool}`, which is no pool of keep-busy.toml"),
            ));
        }
        if trigger.value.key.is_none() {
            problems.push(problem(
                trigger,
                trigger.lines.field("pool"),
                format!("trigger `{name}` fills pool `{pool}` and needs a `key`"),
            ));
        }
    }
    let Some(keep_busy) = &factory.keep_busy else {
        return problems;
    };
    check_zones(factory, keep_busy, &mut problems);
    let bands = factory.bands();
    let mut seen = BTreeSet::new();
    for (index, pool) in keep_busy.value.pools.iter().enumerate() {
        if !seen.insert(pool.name.as_str()) {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.field("pools"),
                format!("two pools are named `{}`", pool.name),
            ));
        }
        if !bands.contains(&pool.band()) {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.field("pools"),
                format!(
                    "pool `{}` has band `{}`, which is not one of {}",
                    pool.name,
                    pool.band(),
                    bands.join(", ")
                ),
            ));
        }
        if pool.cooldown() < MIN_COOLDOWN {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.pool_field(index, "cooldown"),
                format!(
                    "pool `{}` has a `cooldown` below 1h: a failing item would loop",
                    pool.name
                ),
            ));
        }
        if let Some(runner) = &pool.runner
            && !factory.runners.contains_key(runner)
        {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.field("pools"),
                format!(
                    "pool `{}` names runner `{runner}`, which has no file in runners/",
                    pool.name
                ),
            ));
        }
        if pool.share.is_some() {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.pool_field(index, "share"),
                format!(
                    "pool `{}` has `share`, which `weight` replaced: give the weighted pools a relative `weight` each",
                    pool.name
                ),
            ));
        }
        if let Some(weight) = pool
            .weight
            .filter(|weight| !(1..=MAX_WEIGHT).contains(weight))
        {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.pool_field(index, "weight"),
                format!(
                    "pool `{}` has `weight = {weight}`: give a whole number from 1 to {MAX_WEIGHT}, or no weight to wait for the pools above it",
                    pool.name
                ),
            ));
        }
    }
    check_weight_gap(keep_busy, &mut problems);
    problems
}

/// The largest `weight`: the 20 picks the weights split must still hold a pick of the lightest pool.
const MAX_WEIGHT: u32 = 10;

/// A pool without `weight` between two weighted pools: it would wait for the weighted pool below it.
fn check_weight_gap(keep_busy: &Loaded<KeepBusy>, problems: &mut Vec<Problem>) {
    let pools = &keep_busy.value.pools;
    let weighted: Vec<usize> = (0..pools.len())
        .filter(|at| pools[*at].weight.is_some())
        .collect();
    let (Some(first), Some(last)) = (weighted.first(), weighted.last()) else {
        return;
    };
    for (index, pool) in pools.iter().enumerate().take(*last).skip(*first) {
        if pool.weight.is_none() {
            problems.push(problem(
                keep_busy,
                keep_busy.lines.pool_field(index, "name"),
                format!(
                    "pool `{}` has no `weight` but sits between weighted pools: give it a `weight`, or move it above or below them",
                    pool.name
                ),
            ));
        }
    }
}

/// The `[zones]` table: one source of the zone, workflows that exist, and a lead for hands-off.
fn check_zones(factory: &Factory, keep_busy: &Loaded<KeepBusy>, problems: &mut Vec<Problem>) {
    let zones = &keep_busy.value.zones;
    let at = keep_busy.lines.field("zones");
    let mut refuse = |message: String| problems.push(problem(keep_busy, at, message));
    match (zones.from, &zones.field, &zones.prefix) {
        (ZoneFrom::Field, None, _) => {
            refuse("`[zones]` has `from = \"field\"` and needs `field`: the issue field that names the zone".into())
        }
        (ZoneFrom::Field, _, Some(_)) => {
            refuse("`[zones]` has `from = \"field\"`, which takes no `prefix`".into())
        }
        (ZoneFrom::Label, Some(_), _) => {
            refuse("`[zones]` has `field`, which needs `from = \"field\"`".into())
        }
        _ => {}
    }
    for (code, reason) in zones.green.iter().flat_map(|green| &green.acknowledge) {
        if !GREEN_CODES.iter().any(|known| known.as_str() == code) {
            refuse(format!(
                "`[zones.green]` acknowledges `{code}`, which is no warning code of `[zones.green]`: it takes {}",
                GREEN_CODES.map(|known| format!("`{known}`")).join(", ")
            ));
        } else if reason.trim().is_empty() {
            refuse(format!(
                "`[zones.green]` acknowledges `{code}` with an empty reason: say why the factory keeps it"
            ));
        }
    }
    for (name, workflow) in zones.workflows() {
        if !factory.workflows.contains_key(workflow) {
            refuse(format!(
                "`[zones.{name}]` names workflow `{workflow}`, which does not exist"
            ));
        }
    }
    let hands_off = [Zone::Green, Zone::Yellow].into_iter().filter(|zone| {
        zones.run(*zone).map(|run| run.intervention) == Some(Intervention::HandsOff)
    });
    for zone in hands_off {
        for (name, trigger) in &factory.triggers {
            if trigger.value.pool.is_some() && trigger.value.lead.is_none() {
                refuse(format!(
                    "`[zones.{}]` is `hands-off`, so trigger `{name}`, which fills pool `{}`, needs a `lead`: the agent that answers asks in the person's place",
                    zone.as_str(),
                    trigger.value.pool.as_deref().unwrap_or_default()
                ));
            }
        }
    }
}

/// What `priory check` warns of: a pool no trigger fills, a pool trigger whose tasks are staged,
/// and a green any setter can start that reaches an autonomous irreversible step.
pub fn warnings(factory: &Factory) -> Vec<Warning> {
    let mut warnings = Vec::new();
    for (name, trigger) in &factory.triggers {
        if let Some(pool) = &trigger.value.pool
            && trigger.value.staged == Some(true)
        {
            warnings.push(
                problem(
                    trigger,
                    trigger.lines.field("staged"),
                    format!(
                        "trigger `{name}` fills pool `{pool}` with `staged = true`: its picked tasks stop before writing"
                    ),
                )
                .into(),
            );
        }
    }
    let Some(keep_busy) = &factory.keep_busy else {
        return warnings;
    };
    warn_trusted_green(factory, keep_busy, &mut warnings);
    warn_stale_acknowledgements(keep_busy, &mut warnings);
    for pool in &keep_busy.value.pools {
        let filled = factory
            .triggers
            .values()
            .any(|trigger| trigger.value.pool.as_deref() == Some(pool.name.as_str()));
        if !filled {
            warnings.push(
                problem(
                    keep_busy,
                    keep_busy.lines.field("pools"),
                    format!(
                        "no trigger fills pool `{}`: give a trigger `pool = \"{}\"`",
                        pool.name, pool.name
                    ),
                )
                .into(),
            );
        }
    }
    warnings
}

/// With `trust = "any"`, a hands-off green task that no person started can reach each
/// `autonomous` irreversible step of the workflows it runs. With `person`, a person set the label.
fn warn_trusted_green(
    factory: &Factory,
    keep_busy: &Loaded<KeepBusy>,
    warnings: &mut Vec<Warning>,
) {
    let zones = &keep_busy.value.zones;
    let Some(run) = zones.run(Zone::Green) else {
        return;
    };
    if zones.green_trust() != Some(Trust::Any) || run.intervention != Intervention::HandsOff {
        return;
    }
    let code = WarningCode::GreenTrustsAny;
    let acknowledgement = match zones
        .green
        .as_ref()
        .and_then(|green| green.acknowledge.get(code.as_str()))
    {
        Some(reason) => Acknowledgement::Kept(reason.clone()),
        None => Acknowledgement::Open,
    };
    let names: BTreeSet<&str> = match run.workflow {
        Some(workflow) => BTreeSet::from([workflow]),
        None => factory
            .triggers
            .values()
            .filter(|trigger| trigger.value.pool.is_some())
            .map(|trigger| trigger.value.workflow.as_str())
            .collect(),
    };
    for name in names {
        let Some(workflow) = factory.workflows.get(name) else {
            continue;
        };
        let autonomous = workflow.value.steps.iter().filter(|step| {
            step.effect == crate::factory::Effect::Irreversible && step.autonomous.is_some()
        });
        for step in autonomous {
            warnings.push(Warning {
                problem: problem(
                    keep_busy,
                    keep_busy.lines.field("zones"),
                    format!(
                        "`[zones.green]` has `trust = \"any\"` and workflow `{name}` runs irreversible step `{}` autonomously: an item whose green label no person set can reach it with no person",
                        step.id
                    ),
                ),
                code: Some(code),
                acknowledgement: acknowledgement.clone(),
            });
        }
    }
}

/// An acknowledgement in `[zones.green]` whose warning no longer fires, such as after `trust`
/// went back to `person`.
fn warn_stale_acknowledgements(keep_busy: &Loaded<KeepBusy>, warnings: &mut Vec<Warning>) {
    let Some(green) = &keep_busy.value.zones.green else {
        return;
    };
    for code in GREEN_CODES {
        let fired = warnings.iter().any(|warning| warning.code == Some(code));
        if fired || !green.acknowledge.contains_key(code.as_str()) {
            continue;
        }
        warnings.push(Warning {
            problem: problem(
                keep_busy,
                keep_busy.lines.field("zones"),
                format!(
                    "`[zones.green]` acknowledges `{code}`, which no longer fires: remove the key"
                ),
            ),
            code: Some(code),
            acknowledgement: Acknowledgement::Stale,
        });
    }
}

fn pool_names(factory: &Factory) -> BTreeSet<&str> {
    factory
        .keep_busy
        .iter()
        .flat_map(|keep_busy| &keep_busy.value.pools)
        .map(|pool| pool.name.as_str())
        .collect()
}

fn problem<T>(loaded: &Loaded<T>, line: Option<usize>, message: String) -> Problem {
    Problem {
        file: loaded.file.clone(),
        at: line.map(|line| line.to_string()),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn one_zone_label_gives_its_zone_and_anything_else_is_red() {
        for (labels, zone) in [
            (vec!["zone:yellow", "bug"], Zone::Yellow),
            (vec!["zone:green"], Zone::Green),
            (vec!["zone:red"], Zone::Red),
            (vec!["bug"], Zone::Red),
            (vec![], Zone::Red),
            (vec!["zone:yellow", "zone:green"], Zone::Red),
            (vec!["zone:yellow", "zone:yellow"], Zone::Yellow),
            (vec!["zone:blue"], Zone::Red),
            (vec!["zone:Yellow"], Zone::Red),
        ] {
            assert_eq!(
                Zone::of(labels.iter().copied(), "zone:"),
                zone,
                "{labels:?}"
            );
        }
    }

    #[test]
    fn the_zone_table_reads_a_prefix_or_a_field_and_runs_each_zone() {
        let zones: Zones =
            toml::from_str("prefix = \"agent:\"\n[green]\nworkflow = \"ship\"\n").unwrap();
        assert_eq!(
            zones.of(["agent:green", "zone:yellow"], |_| None),
            Zone::Green
        );
        assert_eq!(
            zones.run(Zone::Green),
            Some(Run {
                intervention: Intervention::HandsOff,
                workflow: Some("ship")
            })
        );
        assert_eq!(
            zones.run(Zone::Yellow),
            Some(Run {
                intervention: Intervention::Plan,
                workflow: None
            })
        );
        assert_eq!(zones.run(Zone::Red), None);
        assert_eq!(Zones::default().run(Zone::Green), None);

        let field: Zones = toml::from_str("from = \"field\"\nfield = \"zone\"\n").unwrap();
        let value = |name: &str| (name == "zone").then_some("yellow");
        assert_eq!(field.of(["zone:green"], value), Zone::Yellow);
        assert_eq!(field.of(["zone:green"], |_| None), Zone::Red);
    }

    #[test]
    fn a_pool_settles_for_30_minutes_unless_it_sets_settle() {
        let pool: Pool = toml::from_str("name = \"backlog\"\n").unwrap();
        assert_eq!(pool.settle(), Duration::from_secs(1800));
        let pool: Pool = toml::from_str("name = \"backlog\"\nsettle = \"2h\"\n").unwrap();
        assert_eq!(pool.settle(), Duration::from_secs(7200));
    }

    #[test]
    fn green_trusts_a_person_by_default_and_any_setter_on_request() {
        let person: Zones = toml::from_str("[green]\n").unwrap();
        assert_eq!(person.green_trust(), Some(Trust::Person));
        let any: Zones = toml::from_str("[green]\ntrust = \"any\"\n").unwrap();
        assert_eq!(any.green_trust(), Some(Trust::Any));
        assert_eq!(Zones::default().green_trust(), None);
        let refused = toml::from_str::<Zones>("[green]\ntrust = \"maybe\"\n").unwrap_err();
        assert!(
            refused
                .message()
                .contains("unknown variant `maybe`, expected `person` or `any`"),
            "{refused}"
        );
        assert!(toml::from_str::<Zones>("[yellow]\ntrust = \"any\"\n").is_err());
    }

    proptest! {
        #[test]
        fn any_labels_give_a_zone_that_is_yellow_only_from_one_yellow_label(
            labels in prop::collection::vec(prop_oneof![
                Just("zone:yellow".to_owned()),
                Just("zone:green".to_owned()),
                "zone:[a-z]{0,6}",
                ".{0,12}",
            ], 0..6),
        ) {
            let zone = Zone::of(labels.iter().map(String::as_str), "zone:");
            let zones: BTreeSet<_> = labels.iter().filter_map(|label| label.strip_prefix("zone:")).collect();
            prop_assert_eq!(zone == Zone::Yellow, zones.len() == 1 && zones.contains("yellow"));
        }
    }
}
