//! `scorers/<name>.toml` and `benchmarks/<name>.toml`.

use super::duration;
use schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

/// `scorers/<name>.toml` or `.yaml`: a question that grades one finished run, or for `held` a merged
/// task, with `pass` or `fail`. The file name is the scorer's name.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "scorer")]
pub struct Scorer {
    /// What the scorer checks, in one line.
    pub description: String,
    /// What it reads: `result`, `diff`, `ask` or `merge`.
    pub on: ScoreOn,
    /// How it answers: `outcome`, `command`, `ask-shape`, `judge`, `held`, `intent` or `decision`.
    pub kind: ScoreKind,
    /// For `outcome`, the outcomes that pass. For `ask-shape`, what every ask must show: `short`,
    /// `whatWaits` and `nextAction`.
    #[serde(default)]
    pub expect: Vec<String>,
    /// For `command`, an executable in the factory folder: exit 0 passes, 1 fails, any other
    /// ending is an error. For `intent` and `decision`, a decision model in the factory folder: it
    /// reads the questions as JSON on stdin and prints the answers as JSON.
    pub run: Option<PathBuf>,
    /// For `command`, `intent` and `decision`, how long it may run before Priory kills it; 20
    /// minutes for `command`, 30 seconds for `intent` and 5 seconds for `decision` when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
    /// For `intent` and `decision`, the environment variable that holds the decision model's key,
    /// never the key itself. `run` sees it, `PATH` and `HOME`, and no other variable.
    pub key_env: Option<String>,
    /// For `judge`, the model that grades, such as `opus`.
    pub model: Option<String>,
    /// For `judge`, the file beside the scorer that holds the judge's whole prompt.
    pub prompt: Option<PathBuf>,
    /// For `judge`, the file beside the scorer that holds its labeled cases, named `*.eval.toml`.
    /// For `intent`, the same, which its verdicts need before they count in the attention report.
    /// For `decision`, the same, in the judge's shape: it may name a judge's own file.
    pub evaluation: Option<PathBuf>,
    /// For `judge`, `intent` and `decision`, the least share of labeled cases it must get right
    /// before its verdict counts; 0.8 when unset.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub agreement: Option<f64>,
    /// For `held`, when the daemon grades the task: `merged + <n>` with a unit of `m`, `h` or
    /// `d`, such as `merged + 7d`.
    #[serde(default, deserialize_with = "held_after")]
    #[schemars(
        with = "Option<String>",
        regex(pattern = r"^merged *\+ *0*[1-9][0-9]*[mhd]$")
    )]
    pub after: Option<HeldAfter>,
    /// For `held`, the signals that fail it when they happened by the moment `after` names:
    /// `changes-requested`, `red-after-merge`, `reverted`, `marked-wrong` or `fixed`.
    #[serde(default)]
    pub fails: Vec<String>,
    /// For `decision`, the least probability of `yes` that passes; at or under one minus it
    /// fails, and between is no score. 0.9 when unset.
    #[schemars(range(min = 0.5, max = 1.0))]
    pub threshold: Option<f64>,
    /// For `decision`, the most calls the scorer makes in a local day; 200 when unset.
    #[schemars(range(min = 1))]
    pub daily_calls: Option<u32>,
}

/// What a `held` scorer may name in `fails`: the outcome labels that can follow a merge, and
/// `fixed`, a later task's `fixes` relation to the task.
pub const HELD_SIGNALS: [&str; 5] = [
    "changes-requested",
    "red-after-merge",
    "reverted",
    "marked-wrong",
    "fixed",
];

/// When a `held` scorer grades a task: a delay after the task's merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldAfter {
    /// How long after the merge.
    pub delay: Duration,
    /// The key as the file wrote it, such as `merged + 7d`.
    pub text: String,
}

fn held_after<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<HeldAfter>, D::Error> {
    let text = String::deserialize(input)?;
    parse_after(&text).map(Some).ok_or_else(|| {
        serde::de::Error::custom(format!(
            "{text:?} is not a moment such as \"merged + 7d\": a delay in m, h or d after the merge"
        ))
    })
}

/// `merged + <n><unit>`, with `m`, `h` or `d` as the unit and a delay of at least one unit.
pub fn parse_after(text: &str) -> Option<HeldAfter> {
    let delay = text
        .strip_prefix("merged")?
        .trim_start()
        .strip_prefix('+')?
        .trim_start();
    let seconds = [("m", 60), ("h", 3600), ("d", 86_400)]
        .into_iter()
        .find_map(|(unit, scale)| {
            delay
                .strip_suffix(unit)?
                .parse::<u64>()
                .ok()?
                .checked_mul(scale)
        })
        .filter(|seconds| (1..=i64::MAX as u64).contains(seconds))?;
    Some(HeldAfter {
        delay: Duration::from_secs(seconds),
        text: text.to_owned(),
    })
}

/// The share of labeled cases a judge must get right when its file names no `agreement`.
pub const AGREEMENT: f64 = 0.8;

impl Scorer {
    pub fn timeout(&self) -> Duration {
        let default = match self.kind {
            ScoreKind::Intent => 30,
            ScoreKind::Decision => 5,
            _ => 20 * 60,
        };
        self.timeout.unwrap_or(Duration::from_secs(default))
    }

    pub fn threshold(&self) -> f64 {
        self.threshold.unwrap_or(0.9)
    }

    pub fn daily_calls(&self) -> u32 {
        self.daily_calls.unwrap_or(200)
    }

    pub fn agreement(&self) -> f64 {
        self.agreement.unwrap_or(AGREEMENT)
    }
}

/// What a scorer reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ScoreOn {
    /// The run's result: its outcome, summary, evidence and the other fields.
    Result,
    /// The result's commit, against the commit the task started from.
    Diff,
    /// The asks the run made.
    Ask,
    /// What followed the task's merge.
    Merge,
}

impl ScoreOn {
    pub fn name(self) -> &'static str {
        match self {
            ScoreOn::Result => "result",
            ScoreOn::Diff => "diff",
            ScoreOn::Ask => "ask",
            ScoreOn::Merge => "merge",
        }
    }
}

/// How a scorer answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ScoreKind {
    /// Passes a result whose outcome is in `expect`.
    Outcome,
    /// Runs `run` in a scratch checkout of the result's commit.
    Command,
    /// Passes when every ask shows each part `expect` names.
    AskShape,
    /// Asks `model` to grade the change, once its calibration agrees with a person's labels.
    Judge,
    /// Grades a merged task when `after` comes: fails when a signal of `fails` happened by then.
    Held,
    /// Asks the decision model `run` yes or no questions drawn from the trigger's intent and
    /// no-op cases.
    Intent,
    /// Asks the decision model `run` whether the change does what was asked, once its calibration
    /// agrees with a person's labels.
    Decision,
}

impl ScoreKind {
    pub fn name(self) -> &'static str {
        match self {
            ScoreKind::Outcome => "outcome",
            ScoreKind::Command => "command",
            ScoreKind::AskShape => "ask-shape",
            ScoreKind::Judge => "judge",
            ScoreKind::Held => "held",
            ScoreKind::Intent => "intent",
            ScoreKind::Decision => "decision",
        }
    }
}

/// `benchmarks/<name>.toml` or `.yaml`: the cases a comparison replays and the scorers that grade
/// them. The file name is the benchmark's name.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "benchmark")]
pub struct Benchmark {
    /// What the cases are, in one line.
    pub description: String,
    /// The workflow the cases ran.
    pub workflow: String,
    /// The scorer whose verdict the comparison gives: one that reads `result` or `diff`.
    pub primary: String,
    /// Other scorers, shown beside the primary one with no verdict.
    #[serde(default)]
    pub scorers: Vec<String>,
    /// The case folders, each relative to the benchmark file's folder.
    pub cases: Vec<PathBuf>,
}

/// The parts of an ask's shape an `ask-shape` scorer can expect.
pub const ASK_SHAPE: [&str; 3] = ["short", "whatWaits", "nextAction"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::load;
    use proptest::prelude::*;
    use std::fs;

    const SCORER: &str =
        "description = \"Passed.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"passed\"]\n";

    const HELD: &str = "description = \"Held.\"\non = \"merge\"\nkind = \"held\"\nafter = \"merged + 7d\"\nfails = [\"reverted\"]\n";

    #[test]
    fn after_reads_a_delay_in_minutes_hours_or_days_after_the_merge() {
        let delay = |text: &str| parse_after(text).map(|after| after.delay.as_secs());
        assert_eq!(delay("merged + 7d"), Some(7 * 86_400));
        assert_eq!(delay("merged+90m"), Some(5400));
        assert_eq!(delay("merged + 2h"), Some(7200));
        for refused in [
            "merged + 0d",
            "merged + 7",
            "merged - 7d",
            "done + 7d",
            "merged + 1w",
            "",
        ] {
            assert_eq!(delay(refused), None, "{refused}");
        }
    }

    const BENCHMARK: &str = "description = \"Cases.\"\nworkflow = \"implement\"\nprimary = \"passed\"\nscorers = [\"gate\"]\ncases = [\"cases/one\"]\n";

    fn load_scorer(text: &[u8], case: usize) {
        load_file("scorers", text, case);
    }

    fn load_benchmark(text: &[u8], case: usize) {
        load_file("benchmarks", text, case);
    }

    /// Loads and checks a factory whose `folder` holds one file, `text`.
    fn load_file(folder: &str, text: &[u8], case: usize) {
        let dir = std::env::temp_dir()
            .join(format!("priory-{folder}-{}", std::process::id()))
            .join(case.to_string());
        fs::create_dir_all(dir.join(folder)).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"demo\"").unwrap();
        fs::write(dir.join(folder).join("any.toml"), text).unwrap();
        let (factory, _) = load(&dir);
        crate::rules::check(&factory);
        let _ = fs::remove_dir_all(&dir);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn a_scorer_file_of_any_shape_loads_or_is_refused_without_panicking(
            text in proptest::string::string_regex("[a-z_\\- =\"'\\[\\]{}.,0-9\\n#]{0,200}").unwrap(),
            at in 0..SCORER.len(),
            byte in any::<u8>(),
            cut in 0..SCORER.len(),
        ) {
            load_scorer(text.as_bytes(), 0);
            let mut mutated = SCORER.as_bytes().to_vec();
            mutated[at] = byte;
            load_scorer(&mutated, 1);
            load_scorer(&SCORER.as_bytes()[..cut], 2);
            load_scorer(format!("{SCORER}{text}").as_bytes(), 3);
        }

        #[test]
        fn a_held_scorer_file_of_any_shape_loads_or_is_refused_without_panicking(
            after in proptest::string::string_regex("[a-z +\\-0-9]{0,30}").unwrap(),
            at in 0..HELD.len(),
            byte in any::<u8>(),
        ) {
            // Cases of their own: the other scorer test loads into 0 to 3 at the same time.
            load_scorer(HELD.replace("merged + 7d", &after).as_bytes(), 10);
            let mut mutated = HELD.as_bytes().to_vec();
            mutated[at] = byte;
            load_scorer(&mutated, 11);
            let parsed = parse_after(&after);
            prop_assert!(parsed.is_none_or(|parsed| parsed.delay.as_secs() >= 60));
        }

        #[test]
        fn a_benchmark_file_of_any_shape_loads_or_is_refused_without_panicking(
            text in proptest::string::string_regex("[a-z_\\- =\"'\\[\\]{}.,/0-9\\n#]{0,200}").unwrap(),
            at in 0..BENCHMARK.len(),
            byte in any::<u8>(),
            cut in 0..BENCHMARK.len(),
        ) {
            load_benchmark(text.as_bytes(), 0);
            let mut mutated = BENCHMARK.as_bytes().to_vec();
            mutated[at] = byte;
            load_benchmark(&mutated, 1);
            load_benchmark(&BENCHMARK.as_bytes()[..cut], 2);
            load_benchmark(format!("{BENCHMARK}{text}").as_bytes(), 3);
        }
    }
}
