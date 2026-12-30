//! The values a loaded factory gives the daemon, with their defaults.

use super::{
    Agent, AutoAnswer, BANDS, Backend, BatchDefaults, BlockerCloses, CloudwatchWebhook, Consult,
    DESK_REPEAT, DIALOG_TIMEOUT, Decision, EventLog, Factory, Fair, FigmaWebhook, GithubWebhook,
    HoneycombWebhook, IntercomWebhook, JAM_AFTER, LINKS, LinearWebhook, Link, Moment,
    PATTERN_LEAST, Preview, REVIEW_LIMIT_NOTICE, Recipe, RequestDefaults, Resume, Review, Sandbox,
    Search, SentryWebhook, Serve, SlackShortcut, Sweep, Telemetry, Upgrade, VIEWS, View,
    app_token_env, cloudwatch_secret_env, figma_secret_env, honeycomb_secret_env,
    intercom_secret_env, linear_secret_env, secret_env, sentry_secret_env, token_env,
};
use crate::lanes::Lanes;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

impl Factory {
    /// Whether the tasks of `trigger` are staged, so no irreversible step of theirs runs.
    pub fn staged(&self, trigger: &str) -> bool {
        self.triggers
            .get(trigger)
            .is_some_and(|trigger| trigger.value.staged == Some(true))
    }

    /// The factory's lanes, or the built-in ones: no rules and the `{team}/misc` fallback.
    pub fn lanes(&self) -> &Lanes {
        static BUILT_IN: Lanes = Lanes {
            fallback: None,
            rules: Vec::new(),
            lane: BTreeMap::new(),
        };
        self.lanes.as_ref().map_or(&BUILT_IN, |lanes| &lanes.value)
    }

    /// The factory's `[sweep]` table, or the built-in sweep alone.
    pub fn sweep(&self) -> &Sweep {
        static BUILT_IN: Sweep = Sweep {
            every: None,
            scripts: Vec::new(),
            after: None,
            agent: None,
            repo: None,
            reclaim: None,
        };
        self.settings
            .as_ref()
            .map_or(&BUILT_IN, |settings| &settings.value.sweep)
    }

    /// The factory's `[log]` table, or herdr-bus's file.
    pub fn log(&self) -> &EventLog {
        static BUILT_IN: EventLog = EventLog {
            backend: Backend::HerdrBus,
            url_env: None,
            timeout: None,
            task_details: false,
            task_screens: false,
        };
        self.settings
            .as_ref()
            .map_or(&BUILT_IN, |settings| &settings.value.log)
    }

    /// The factory's `[search]` table, or keyword search with no summarizer.
    pub fn search(&self) -> &Search {
        static BUILT_IN: Search = Search {
            tldr: None,
            embeddings: false,
            model: None,
            command: None,
        };
        self.settings
            .as_ref()
            .map_or(&BUILT_IN, |settings| &settings.value.search)
    }

    /// The factory's `[review]` table, or the built-in guide writer.
    pub fn review(&self) -> &Review {
        static BUILT_IN: Review = Review { guide: None };
        self.settings
            .as_ref()
            .map_or(&BUILT_IN, |settings| &settings.value.review)
    }

    /// The sandbox the workflow `name` turns on, with its name, if any.
    pub fn sandbox_of(&self, name: &str) -> Option<(&str, &Sandbox)> {
        let wanted = self.workflows.get(name)?.value.sandbox.as_deref()?;
        let (name, sandbox) = self
            .settings
            .as_ref()?
            .value
            .sandboxes
            .get_key_value(wanted)?;
        Some((name.as_str(), sandbox))
    }

    /// Whether any workflow turns on a sandbox with a network list.
    pub fn networked(&self) -> bool {
        self.workflows
            .keys()
            .filter_map(|name| self.sandbox_of(name))
            .any(|(_, sandbox)| sandbox.network.is_some())
    }

    /// Whether any workflow turns a sandbox on.
    pub fn sandboxed(&self) -> bool {
        self.workflows
            .values()
            .any(|workflow| workflow.value.sandbox.is_some())
    }

    /// The factory's `[guard]` table, or none on top of the built-in guards.
    pub fn guards(&self) -> crate::guard::Guards {
        self.settings
            .as_ref()
            .map(|settings| settings.value.guard.clone())
            .unwrap_or_default()
    }

    /// The factory's `[private]` table, when it holds a repository and a term.
    pub fn private(&self) -> Option<&crate::private::Private> {
        let private = &self.settings.as_ref()?.value.private;
        (!private.repos.is_empty() && !private.terms.is_empty()).then_some(private)
    }

    /// The recipe of `repo` that runs at `moment`, if the factory has one.
    pub fn recipe(&self, repo: &str, moment: Moment) -> Option<&Recipe> {
        self.settings
            .as_ref()?
            .value
            .repos
            .get(repo)?
            .recipe(moment)
    }

    /// The build output folders `[repos]` names for `repo`, if any.
    pub fn build(&self, repo: &str) -> Option<&[String]> {
        self.settings
            .as_ref()?
            .value
            .repos
            .get(repo)?
            .build
            .as_deref()
    }

    /// How long one git, gh or tmux command may run; 5 minutes when unset.
    pub fn command_timeout(&self) -> Duration {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.command_timeout)
            .unwrap_or(Duration::from_secs(300))
    }

    /// The machine `[intake] host` names when it is not `here`, the host name of this machine: the
    /// intake must not run here.
    pub fn intake_elsewhere(&self, here: Option<&str>) -> Option<&str> {
        let host = self.settings.as_ref()?.value.intake.host.as_deref()?;
        (here != Some(host)).then_some(host)
    }

    /// How long a source's polls fail before the intake reports it; 15 minutes when unset.
    pub fn intake_alarm_after(&self) -> Duration {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.intake.alarm_after)
            .unwrap_or(Duration::from_secs(15 * 60))
    }

    /// How many `pre` scripts run at once in the intake, and apart from it in the server.
    pub fn pre_scripts(&self) -> usize {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.intake.pre_scripts)
            .map_or(4, |scripts| scripts.get() as usize)
    }

    /// The variable that holds the GitHub token of each repository owner, from `[intake]`.
    pub fn github_tokens(&self) -> Option<&BTreeMap<String, String>> {
        self.settings
            .as_ref()
            .map(|settings| &settings.value.intake.github_tokens)
    }

    /// The login the runners' `gh` posts as, from `[intake] github_login`.
    pub fn github_login(&self) -> Option<&str> {
        let settings = self.settings.as_ref()?;
        settings.value.intake.github_login.as_deref()
    }

    /// When a Linear blocker stops blocking, from `[intake] linear_blocker_closes`.
    pub fn linear_blocker_closes(&self) -> BlockerCloses {
        self.settings
            .as_ref()
            .map_or_else(BlockerCloses::default, |settings| {
                settings.value.intake.linear_blocker_closes
            })
    }

    /// How long a gated command waits on the runner named `host` before it gives up; none never does.
    pub fn give_up_after(&self, host: Option<&str>) -> Option<Duration> {
        host.and_then(|host| self.runners.get(host))
            .and_then(|runner| runner.value.memory.give_up_after)
            .or_else(|| self.settings.as_ref()?.value.memory.give_up_after)
    }

    /// The OTLP/HTTP base URL the daemon exports spans to; none sends nothing.
    pub fn otlp(&self) -> Option<&str> {
        let telemetry = self.settings.as_ref()?.value.telemetry.as_ref()?;
        Some(telemetry.otlp.as_str())
    }

    /// The `[telemetry]` table, if the factory exports anything.
    pub fn telemetry(&self) -> Option<&Telemetry> {
        self.settings.as_ref()?.value.telemetry.as_ref()
    }

    /// The decision model that sorts feedback, if the factory names one.
    pub fn triage(&self) -> Option<&Decision> {
        self.settings.as_ref()?.value.decisions.triage.as_ref()
    }

    /// The decision model that drops or bands the requests of a trigger that names it, if any.
    pub fn intake(&self) -> Option<&Decision> {
        self.settings.as_ref()?.value.decisions.intake.as_ref()
    }

    /// The decision model that must agree before the daemon answers an ask by `auto_answer`.
    pub fn asks(&self) -> Option<&Decision> {
        self.settings.as_ref()?.value.decisions.asks.as_ref()
    }

    /// The environment variable that holds the OTLP exporter's headers, if it sends any.
    pub fn otlp_headers_env(&self) -> Option<&str> {
        let telemetry = self.settings.as_ref()?.value.telemetry.as_ref()?;
        telemetry.headers_env.as_deref()
    }

    /// Whether the daemon sends desktop notifications.
    pub fn desktop_notifications(&self) -> bool {
        let notify = self
            .settings
            .as_ref()
            .and_then(|settings| settings.value.notify.as_ref());
        notify.is_some_and(|notify| notify.desktop)
    }

    /// Whether the daemon skips the steps of a pass that have nothing new to read.
    pub fn skip_quiet(&self) -> bool {
        (self.settings.as_ref()).is_some_and(|settings| settings.value.daemon.skip_quiet)
    }

    /// How long an unacknowledged desk item waits before it notifies again.
    pub fn desk_repeat(&self) -> Duration {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.desk.repeat)
            .unwrap_or(DESK_REPEAT)
    }

    /// How Claude Code resumes a session it offers to resume from a summary.
    pub fn resume(&self) -> Resume {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.sessions.resume)
            .unwrap_or_default()
    }

    /// How long a dialog may hold a run's prompts back before the daemon ends the run.
    pub fn dialog_timeout(&self) -> Duration {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.sessions.dialog_timeout)
            .unwrap_or(DIALOG_TIMEOUT)
    }

    /// Whether Priory records folder trust for its own worktrees and clones.
    pub fn trust_worktrees(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.value.trust_worktrees)
    }

    /// Whether the factory names `repo`: a trigger's, the sweeper's, or a `[repos]` key.
    pub fn names_repo(&self, repo: &str) -> bool {
        self.named_repos().any(|named| named == repo)
    }

    /// The repositories the factory names, each as written: the `[repos]` keys, the sweeper's
    /// and the triggers'.
    pub fn named_repos(&self) -> impl Iterator<Item = &str> {
        let settings = self.settings.as_ref().map(|settings| &settings.value);
        settings
            .into_iter()
            .flat_map(|settings| {
                settings
                    .repos
                    .keys()
                    .map(String::as_str)
                    .chain(settings.sweep.repo.as_deref())
            })
            .chain(
                self.triggers
                    .values()
                    .filter_map(|trigger| trigger.value.repo.as_deref()),
            )
    }

    /// The defaults of `priory add`; none makes it need `--workflow`.
    pub fn request(&self) -> Option<&RequestDefaults> {
        self.settings.as_ref()?.value.request.as_ref()
    }

    /// The workflows a person may request from the Add controls, by name.
    pub fn requestable(&self) -> Vec<String> {
        let names = self.workflows.keys().filter(|name| !self.opted_out(name));
        names.cloned().collect()
    }

    /// The workflows the factory keeps from the Add controls, by name.
    pub fn not_requestable(&self) -> Vec<String> {
        let names = self.workflows.keys().filter(|name| self.opted_out(name));
        names.cloned().collect()
    }

    /// Whether the factory has workflow `name` and keeps it from the Add controls.
    fn opted_out(&self, name: &str) -> bool {
        let default = self.request().map(|request| request.workflow.as_str());
        let workflow = self.workflows.get(name);
        default != Some(name) && workflow.is_some_and(|workflow| !workflow.value.requestable)
    }

    /// The `[batch]` table: how `priory batch add` plans batches.
    pub fn batch(&self) -> Option<&BatchDefaults> {
        self.settings.as_ref()?.value.batch.as_ref()
    }

    /// Which releases the daemon installs by itself; none when unset.
    pub fn upgrade(&self) -> Option<&Upgrade> {
        self.settings.as_ref()?.value.upgrade.as_ref()
    }

    /// The HTTP server's settings; none listens nowhere.
    pub fn serve(&self) -> Option<&Serve> {
        self.settings.as_ref()?.value.serve.as_ref()
    }

    /// The preview's settings; none runs when unset.
    pub fn preview(&self) -> Option<&Preview> {
        self.settings.as_ref()?.value.preview.as_ref()
    }

    /// The views Priory ships, each replaced by the factory's view of the same name, and the
    /// factory's other views.
    pub fn views(&self) -> BTreeMap<String, View> {
        let mut views: BTreeMap<String, View> = VIEWS
            .iter()
            .map(|(name, text)| {
                let view = toml::from_str(text).expect("a shipped view parses");
                ((*name).to_owned(), view)
            })
            .collect();
        for (name, loaded) in &self.views {
            views.insert(name.clone(), loaded.value.clone());
        }
        views
    }

    /// The command that delivers an outside ask's answer, under the factory folder; none only
    /// stores it.
    pub fn deliver(&self) -> Option<PathBuf> {
        let deliver = self.settings.as_ref()?.value.asks.deliver.as_ref()?;
        Some(self.program(deliver))
    }

    /// The most kept runs a runner holds at once.
    pub fn keep_max(&self) -> u32 {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.keep.max)
            .unwrap_or(2)
    }

    /// How long a kept run may stay idle before its process stops.
    pub fn keep_idle(&self) -> Duration {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.keep.idle)
            .unwrap_or(Duration::from_secs(8 * 3600))
    }

    /// The command that opens a new run of a step with `attach = true`, under the factory folder.
    pub fn attach(&self) -> Option<PathBuf> {
        let attach = self.settings.as_ref()?.value.runs.attach.as_ref()?;
        Some(self.program(attach))
    }

    /// `path` under the factory folder, absolute: a command runs in another folder than the daemon.
    fn program(&self, path: &Path) -> PathBuf {
        let path = self.dir.join(path);
        std::path::absolute(&path).unwrap_or(path)
    }

    /// The folder of the ask command target `name`, under the factory folder when relative.
    pub fn target(&self, name: &str) -> Option<PathBuf> {
        let folder = self.settings.as_ref()?.value.asks.targets.get(name)?;
        Some(self.dir.join(folder))
    }

    /// The scorer that grades a plan no person reads, from `factory.toml`.
    pub fn critic(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.critic.as_deref())
    }

    /// One eligible ask in this many goes to a person anyway, from `factory.toml`.
    pub fn audit(&self) -> u32 {
        self.settings
            .as_ref()
            .map_or(AutoAnswer::default().audit(), |settings| {
                settings.value.auto_answer.audit()
            })
    }

    /// The workflows whose green plans autopilot approves, from `factory.toml`.
    pub fn approve_plans(&self) -> &[String] {
        self.settings
            .as_ref()
            .map_or(&[], |settings| &settings.value.autopilot.approve_plans)
    }

    /// The zone autopilot's end is read in, from `factory.toml`, or the machine's.
    pub fn autopilot_timezone(&self) -> jiff::tz::TimeZone {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.autopilot.timezone.clone())
            .unwrap_or_else(jiff::tz::TimeZone::system)
    }

    /// The judge that reads an approval step's lessons before it asks a person, from `factory.toml`.
    pub fn pre_review(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.pre_review.as_deref())
    }

    /// The command `priory gate` runs, from `factory.toml`.
    pub fn gate(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.gate.as_deref())
    }

    /// The names of the ask command targets besides `worktree`.
    pub fn targets(&self) -> Vec<&str> {
        self.settings
            .iter()
            .flat_map(|settings| settings.value.asks.targets.keys())
            .map(String::as_str)
            .collect()
    }

    /// The factory's links in file order, then each built-in link no entry replaces.
    pub fn links(&self) -> Vec<Link> {
        let own = self
            .settings
            .as_ref()
            .map_or(&[][..], |settings| &settings.value.links[..]);
        let built_in = LINKS
            .iter()
            .filter(|(pattern, _)| !own.iter().any(|link| link.pattern == *pattern))
            .map(|(pattern, url)| Link {
                pattern: (*pattern).to_owned(),
                url: (*url).to_owned(),
            });
        own.iter().cloned().chain(built_in).collect()
    }

    /// The GitHub webhook's settings; none takes no GitHub webhook.
    pub fn github_webhook(&self) -> Option<&GithubWebhook> {
        self.settings
            .as_ref()?
            .value
            .webhooks
            .as_ref()?
            .github
            .as_ref()
    }

    /// The Linear webhook's settings; none takes no Linear webhook.
    pub fn linear_webhook(&self) -> Option<&LinearWebhook> {
        self.settings
            .as_ref()?
            .value
            .webhooks
            .as_ref()?
            .linear
            .as_ref()
    }

    /// The Sentry webhook's settings; none takes no Sentry webhook.
    pub fn sentry_webhook(&self) -> Option<&SentryWebhook> {
        self.settings
            .as_ref()?
            .value
            .webhooks
            .as_ref()?
            .sentry
            .as_ref()
    }

    /// The Figma webhook's settings; none takes no Figma webhook.
    pub fn figma_webhook(&self) -> Option<&FigmaWebhook> {
        self.settings
            .as_ref()?
            .value
            .webhooks
            .as_ref()?
            .figma
            .as_ref()
    }

    /// The CloudWatch webhook's settings; none takes no CloudWatch alarm events.
    pub fn cloudwatch_webhook(&self) -> Option<&CloudwatchWebhook> {
        self.settings
            .as_ref()?
            .value
            .webhooks
            .as_ref()?
            .cloudwatch
            .as_ref()
    }

    /// The Honeycomb webhook's settings; none takes no Honeycomb webhook.
    pub fn honeycomb_webhook(&self) -> Option<&HoneycombWebhook> {
        self.settings
            .as_ref()?
            .value
            .webhooks
            .as_ref()?
            .honeycomb
            .as_ref()
    }

    /// The Intercom webhook's settings; none takes no Intercom webhook.
    pub fn intercom_webhook(&self) -> Option<&IntercomWebhook> {
        self.settings
            .as_ref()?
            .value
            .webhooks
            .as_ref()?
            .intercom
            .as_ref()
    }

    /// The environment variables that hold a secret the factory reads, defaults included, then the
    /// telemetry headers' and the declared secrets' `env`, then the ones a harness may read too, then
    /// the ones `[serve] redact_env` lists.
    pub fn secret_envs(&self) -> Vec<String> {
        let mut names = self.own_secret_envs();
        names.extend(self.shared_secret_envs());
        names.extend(
            self.serve()
                .iter()
                .flat_map(|serve| serve.redact_env.iter().cloned()),
        );
        names
    }

    /// The environment variables that hold a secret the factory reads, defaults included, then the
    /// telemetry headers' variable, then the declared secrets' `env`: every run starts without them.
    pub fn own_secret_envs(&self) -> Vec<String> {
        let mut names = self.daemon_secret_envs();
        names.extend(self.otlp_headers_env().map(str::to_owned));
        names.extend(self.secrets().values().map(|secret| secret.env.clone()));
        names
    }

    /// The environment variables that hold a secret the daemon itself reads, defaults included.
    pub fn daemon_secret_envs(&self) -> Vec<String> {
        let serve = self.serve();
        vec![
            serve.map_or_else(token_env, |serve| serve.token_env.clone()),
            self.github_webhook()
                .map_or_else(secret_env, |hook| hook.secret_env.clone()),
            self.linear_webhook()
                .map_or_else(linear_secret_env, |hook| hook.secret_env.clone()),
            self.sentry_webhook()
                .map_or_else(sentry_secret_env, |hook| hook.secret_env.clone()),
            self.figma_webhook()
                .map_or_else(figma_secret_env, |hook| hook.secret_env.clone()),
            self.cloudwatch_webhook()
                .map_or_else(cloudwatch_secret_env, |hook| hook.secret_env.clone()),
            self.honeycomb_webhook()
                .map_or_else(honeycomb_secret_env, |hook| hook.secret_env.clone()),
            self.intercom_webhook()
                .map_or_else(intercom_secret_env, |hook| hook.secret_env.clone()),
            self.slack_shortcut()
                .map_or_else(app_token_env, |shortcut| shortcut.token_env.clone()),
            self.log().url_env().to_owned(),
        ]
    }

    /// The environment variables that hold a secret both the daemon and a harness may read, such
    /// as a model's API key: runs keep them, as they keep `[serve] redact_env`'s, and screens hide
    /// their values.
    pub fn shared_secret_envs(&self) -> Vec<String> {
        self.triage()
            .map(|decision| decision.key_env.clone())
            .into_iter()
            .collect()
    }

    /// The Slack message shortcut's settings; none takes no shortcut.
    pub fn slack_shortcut(&self) -> Option<&SlackShortcut> {
        self.settings
            .as_ref()?
            .value
            .slack
            .as_ref()?
            .shortcut
            .as_ref()
    }

    /// Whether a task waits for an earlier active task that changes the same files.
    pub fn overlap(&self) -> bool {
        self.settings
            .as_ref()
            .is_none_or(|settings| settings.value.queue.overlap)
    }

    /// The path globs of files that never count toward an overlap.
    pub fn overlap_ignore(&self) -> &[String] {
        self.settings.as_ref().map_or(&[], |settings| {
            settings.value.queue.overlap_ignore.as_slice()
        })
    }

    /// What the queue takes turns between inside a band.
    pub fn fair(&self) -> Option<Fair> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.queue.fair)
    }

    /// How long the head of the queue waits for room before the queue is jammed.
    pub fn jam_after(&self) -> Duration {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.queue.jam_after)
            .unwrap_or(JAM_AFTER)
    }

    /// The agent of the built-in `jam` workflow, if the factory names one.
    pub fn jam_agent(&self) -> Option<&str> {
        self.settings.as_ref()?.value.queue.jam_agent.as_deref()
    }

    /// The bands whose waiting head may stop a run of a lower band.
    pub fn preempt(&self) -> &[String] {
        self.settings
            .as_ref()
            .map_or(&[], |settings| settings.value.queue.preempt.as_slice())
    }

    /// How long a task waits in the queue for each band it moves up in start order, and the
    /// highest band it can reach, the first not in `preempt`; none when unset.
    pub fn age(&self) -> Option<(Duration, usize)> {
        let every = self.settings.as_ref()?.value.queue.age?;
        let preempt = self.preempt();
        let top = self
            .bands()
            .iter()
            .position(|band| !preempt.iter().any(|named| named == band))?;
        Some((every, top))
    }

    /// How many pull requests of a lane or a batch may wait for a person before its new tasks wait.
    pub fn review_limit(&self) -> Option<std::num::NonZeroU32> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.queue.review_limit)
    }

    /// How long a lane's or a batch's count stays at its review limit before the desk shows it.
    pub fn review_limit_notice(&self) -> Duration {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.queue.review_limit_notice)
            .unwrap_or(REVIEW_LIMIT_NOTICE)
    }

    /// The fewest tasks an open failure pattern holds before the desk shows it.
    pub fn pattern_least(&self) -> u32 {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.patterns.least)
            .unwrap_or(PATTERN_LEAST)
    }

    /// Whether a person's review comment can label a step `commented-wrong`.
    pub fn comment_verdicts(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.value.patterns.comments)
    }

    /// How many cloud runs a runner has at once.
    pub fn cloud_max(&self) -> u32 {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.cloud.max)
            .map_or(4, std::num::NonZeroU32::get)
    }

    /// How many cloud sessions one task may start.
    pub fn cloud_sessions(&self) -> u32 {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.cloud.sessions)
            .map_or(10, std::num::NonZeroU32::get)
    }

    /// The gateway's MCP endpoint when cloud runs reach it, which `[cloud] gateway = true` turns on.
    pub fn cloud_gateway(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .map(|settings| &settings.value.cloud)
            .filter(|cloud| cloud.gateway)
            .and_then(|cloud| cloud.gateway_url.as_deref())
    }

    /// Whether a task of `repo` may start cloud sessions.
    pub fn cloud_repo(&self, repo: &str) -> bool {
        self.settings
            .as_ref()
            .and_then(|settings| settings.value.repos.get(repo))
            .is_some_and(|repo| repo.cloud)
    }

    /// The agent's own prompt, then the factory's writing guide.
    pub fn prompt(&self, agent: &Agent) -> String {
        [
            agent.body.trim_end(),
            self.writing.as_deref().unwrap_or("").trim(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
    }

    /// `instructions.md` without its surrounding blank lines, or nothing.
    pub fn instructions(&self) -> &str {
        self.instructions.as_deref().unwrap_or("").trim()
    }

    /// The factory's `[consult]` table, if it has one.
    pub fn consult(&self) -> Option<&Consult> {
        self.settings.as_ref()?.value.consult.as_ref()
    }

    /// The investigators the agent `name` may consult, by name, in `[consult.allow]`'s order.
    pub fn consultable(&self, name: &str) -> &[String] {
        self.consult()
            .and_then(|consult| consult.allow.get(name))
            .map_or(&[], Vec::as_slice)
    }

    /// The index of the investigators the agent `name` may consult, or nothing without any.
    pub fn consult_index(&self, name: &str) -> String {
        let listed: Vec<(&str, &Agent)> = self
            .consultable(name)
            .iter()
            .filter_map(|target| Some((target.as_str(), &self.agents.get(target)?.value)))
            .filter(|(_, agent)| agent.investigator)
            .collect();
        if listed.is_empty() {
            return String::new();
        }
        let mut index =
            "Investigators you can consult with the consult tool, one question each:".to_owned();
        for (target, agent) in listed {
            let description = agent.description.split_whitespace();
            index.push_str(&format!(
                "\n- {target}: {}",
                description.collect::<Vec<_>>().join(" ")
            ));
        }
        index
    }

    pub fn bands(&self) -> Vec<&str> {
        match self
            .settings
            .as_ref()
            .and_then(|settings| settings.value.bands.as_ref())
        {
            Some(bands) => bands.iter().map(String::as_str).collect(),
            None => BANDS.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {

    use crate::factory::load;
    use std::fs;

    #[test]
    fn a_run_keeps_the_model_key_loses_the_telemetry_headers_and_screens_hide_both() {
        let dir = std::env::temp_dir().join(format!("priory-shared-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("factory.toml"),
            "name = \"demo\"\n\n[telemetry]\notlp = \"http://127.0.0.1:4318\"\nheaders_env = \"FAKE_HEADERS\"\n\n\
             [decisions.triage]\nrun = \"python3 jev.py\"\nevaluation = \"triage.eval.toml\"\nkey_env = \"FAKE_MODEL_KEY\"\n",
        )
        .unwrap();
        let (factory, _) = load(&dir);
        let _ = fs::remove_dir_all(&dir);

        let unset = factory.scrub(None, None).unset;
        let hidden = factory.secret_envs();

        for name in ["FAKE_HEADERS", "PRIORY_TOKEN"] {
            assert!(unset.iter().any(|unset| unset == name), "{name}: {unset:?}");
        }
        assert!(
            !unset.iter().any(|unset| unset == "FAKE_MODEL_KEY"),
            "{unset:?}"
        );
        for name in ["FAKE_HEADERS", "FAKE_MODEL_KEY"] {
            assert!(
                hidden.iter().any(|hidden| hidden == name),
                "{name}: {hidden:?}"
            );
        }
    }
}
