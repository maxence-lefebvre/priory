use super::curl::fed;
use super::linear_blockers::{RELEASED, blocking, released, set_blockers};
use super::{
    BASELINE, OUTPUT, Watch, claim, dispatch, id, publish, publish_polled, recent, same_change,
};
use crate::log::{self, Log};
use herdr_bus::{Message, Timestamp};
use priory_factory::factory::{BlockerCloses, FilterValue, Trigger};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, Stdio};

pub(super) const KEY: &str = "LINEAR_API_KEY";
const ENDPOINT: &str = "https://api.linear.app/graphql";
pub(super) const ENTERED: &str = "linear.issue.entered";
pub(super) const LEFT: &str = "linear.issue.left";
pub(super) const VIEW_CHANGED: &str = "linear.view.changed";
pub(super) const CREATED: &str = "linear.issue.created";
pub(super) const STATE_CHANGED: &str = "linear.issue.state_changed";
pub(super) const COMMENTED: &str = "linear.comment.created";
pub(super) const BLOCKERS: &str = "linear.issue.blockers";
pub(super) const UPDATED: &str = "linear.issue.updated";
const ISSUES: &str = "linear.issues";
const COMMENTS: &str = "linear.comments";
const PROJECT: &str = "linear.project:";
/// How many issues or comments a stream's first poll reads.
const FIRST: u64 = 50;
/// How many characters of a changed description `linear.issue.updated` carries.
const EXCERPT: usize = 200;

const ISSUE: &str = "fragment issue on Issue { id identifier title url createdAt updatedAt \
    team { key } project { id name } state { name } creator { displayName } }";
/// An issue's labels, up to Linear's default page of 50.
const LABELS: &str = "labels { nodes { name } }";
/// What an issue of a view or project has beyond `ISSUE`. Its order is kept off the other queries,
/// whose cost the history of each issue already fills, and its labels cost most of a page.
const PLACED: &str =
    "labels(first: 20) { nodes { name } } sortOrder projectMilestone { id sortOrder targetDate }";
const PAGE: &str = "pageInfo { hasNextPage endCursor }";
/// The fields of a history entry that say what an edit changed. Linear records that a description
/// changed, not its text.
const EDITS: &str = "fromTitle toTitle updatedDescription addedLabelIds removedLabelIds \
    fromAssigneeId toAssigneeId fromPriority toPriority";

/// The Linear streams the triggers need, and where each stands: its last marker's data, or none
/// while it is still in its baseline.
pub(super) struct Linear<'a> {
    key: String,
    triggers: Vec<(&'a str, &'a Trigger)>,
    streams: BTreeMap<String, Option<Value>>,
    closes: BlockerCloses,
}

/// What one poll of a stream found: its new events, oldest first, and its new marker data.
pub(super) struct Polled {
    stream: String,
    events: Vec<Message>,
    marker: Value,
}

impl<'a> Linear<'a> {
    /// Reads the API key and where each stream stands. Every Linear trigger polls issues and
    /// comments, so that a task receives its issue's events whatever started it.
    pub(super) fn start(
        bus: &dyn Log,
        triggers: Vec<(&'a str, &'a Trigger)>,
        closes: BlockerCloses,
    ) -> Result<Self, String> {
        let key = std::env::var(KEY)
            .ok()
            .filter(|key| !key.is_empty())
            .ok_or_else(|| {
                format!("{KEY} is not set: the Linear triggers and waits need a Linear API key")
            })?;
        let mut streams: BTreeMap<String, Option<Value>> = triggers
            .iter()
            .filter_map(|(_, trigger)| stream(trigger))
            .map(|stream| (stream, None))
            .collect();
        streams.insert(ISSUES.into(), None);
        streams.insert(COMMENTS.into(), None);
        let interrupted = resume(bus, &mut streams).map_err(|error| error.to_string())?;
        for (stream, events) in interrupted {
            // A stream still in its baseline polls its first page again.
            let Some(Some(marker)) = streams.get_mut(&stream) else {
                continue;
            };
            let newest = events
                .last()
                .expect("an interrupted poll published an event");
            // A crash may have stopped between an event and its task requests.
            if newest.data["baseline"] != true {
                dispatch(bus, &triggers, newest)?;
            }
            *marker = recover(marker, &events);
            publish(bus, &marker_message(&stream, marker))?;
        }
        Ok(Linear {
            key,
            triggers,
            streams,
            closes,
        })
    }

    /// Queries every stream, so that a failing query publishes nothing of its stream, and the error of
    /// each view or project that fails. A failing issues or comments query, which come first, fails
    /// them all, so an outage costs one query. `watching` names the Linear issues whose edits the
    /// issues stream publishes, from each one's time on.
    pub(super) fn fetch(&self, watching: &[Watch]) -> Result<(Vec<Polled>, Vec<String>), String> {
        let now = Timestamp::now();
        let mut watched: BTreeMap<&str, Timestamp> = BTreeMap::new();
        for watch in watching {
            if let Some(issue) = watch.resource.strip_prefix("linear:") {
                let since = watched.entry(issue).or_insert(watch.since);
                *since = (*since).min(watch.since);
            }
        }
        let mut polled = Vec::new();
        let mut failed = Vec::new();
        for (stream, marker) in &self.streams {
            let members = match stream.as_str() {
                ISSUES => Ok(self.issues(marker.as_ref(), &watched)?),
                COMMENTS => Ok(self.comments(marker.as_ref())?),
                _ if stream.starts_with(PROJECT) => self.project(stream, marker.as_ref(), now),
                _ => self.view(stream, marker.as_ref(), now),
            };
            match members {
                Ok(members) => polled.push(members),
                Err(error) => failed.push(format!("{stream} skipped: {error}")),
            }
        }
        Ok((polled, failed))
    }

    /// Publishes what a poll found. With `hooked`, the factory takes Linear's webhook, so an event it
    /// should have published first counts as missed.
    pub(super) fn publish_all(
        &mut self,
        bus: &dyn Log,
        polled: Vec<Polled>,
        hooked: bool,
    ) -> Result<(), String> {
        // Taken at the first state change a webhook may also report, and held so none publishes meanwhile.
        let mut delivered: Option<(std::fs::File, Vec<Message>)> = None;
        for Polled {
            stream,
            events,
            marker,
        } in polled
        {
            let current = self.streams.get_mut(&stream).expect("a polled stream");
            let seen = current
                .as_ref()
                .and_then(|marker| marker["seen"].as_array())
                .cloned()
                .unwrap_or_default();
            let current = current.as_ref() != Some(&marker);
            for event in events {
                // Read again at the stream's position, and handled by an earlier poll.
                if seen.contains(&json!(event.id.to_string())) {
                    continue;
                }
                if event.kind == STATE_CHANGED {
                    let (_, delivered) = match &mut delivered {
                        Some(delivered) => delivered,
                        None => delivered.insert((claim()?, recent(bus)?)),
                    };
                    // A webhook's state change has no history id, so it matches by content.
                    let found = delivered
                        .iter()
                        .position(|other| same_change(other, &event));
                    if let Some(found) = found {
                        // One delivery stands for one history entry.
                        let other = delivered.remove(found);
                        super::counted("linear", "poll", "duplicate");
                        // A webhook names no relation: the poll's copy says what the issue
                        // duplicates. The delivery's triggers alone request tasks.
                        if event.data["duplicate_of"].is_string()
                            && !other.data["duplicate_of"].is_string()
                        {
                            publish(bus, &event)?;
                        }
                        dispatch(bus, &self.triggers, &other)?;
                        continue;
                    }
                }
                let missed = hooked && super::linear_webhook::reports(&event);
                publish_polled(bus, &event, "linear", missed)?;
                dispatch(bus, &self.triggers, &event)?;
            }
            if current {
                publish(bus, &marker_message(&stream, &marker))?;
                self.streams.insert(stream, Some(marker));
            }
        }
        Ok(())
    }

    /// The issues that entered and left a view since its last marker, which holds its members.
    fn view(&self, stream: &str, marker: Option<&Value>, now: Timestamp) -> Result<Polled, String> {
        let view = stream.trim_start_matches("linear.view:");
        let query = format!(
            "query View($view: String!, $after: String) {{ customView(id: $view) {{ \
             filterData issues(first: 100, after: $after) {{ nodes {{ ...issue {PLACED} }} {PAGE} }} }} }} {ISSUE}"
        );
        let path = "/customView/issues";
        let pages = self.pages(&query, json!({ "view": view }), path, true)?;
        let filter = pages[0]["customView"]["filterData"].clone();
        if pages
            .iter()
            .any(|page| page["customView"]["filterData"] != filter)
        {
            return Err(format!(
                "Linear view {view}: its filter changed while the intake read it"
            ));
        }
        let issues = pages.iter().flat_map(|page| connection_nodes(page, path));
        let source = ("view", json!(view));
        self.membership(stream, source, marker, issues, filter, now)
    }

    /// The issues that entered and left a project's members, those its filter keeps.
    fn project(
        &self,
        stream: &str,
        marker: Option<&Value>,
        now: Timestamp,
    ) -> Result<Polled, String> {
        let named = stream.trim_start_matches(PROJECT);
        let (project, filter) = named.split_once(':').unwrap_or((named, "null"));
        let filter: Value = serde_json::from_str(filter).map_err(|error| error.to_string())?;
        let query = format!(
            "query Project($project: String!, $filter: IssueFilter, $after: String) {{ \
             project(id: $project) {{ issues(first: 100, after: $after, filter: $filter) {{ \
             nodes {{ ...issue {PLACED} }} {PAGE} }} }} }} {ISSUE}"
        );
        let path = "/project/issues";
        let variables = json!({ "project": project, "filter": issue_filter(&filter) });
        let issues = self.nodes(&query, variables, path, true)?;
        let source = ("stream", json!(stream));
        self.membership(stream, source, marker, issues.iter(), filter, now)
    }

    /// The descriptions of the issues `ids`, by id. Only the issues that entered a view or project
    /// need one, so the member queries leave them out.
    fn descriptions(&self, ids: &[&str]) -> Result<BTreeMap<String, Value>, String> {
        let mut descriptions = BTreeMap::new();
        for ids in ids.chunks(50) {
            let query = format!(
                "query Described($ids: [ID!], $first: Int!) {{ \
                 issues(filter: {{ id: {{ in: $ids }} }}, first: $first) {{ \
                 nodes {{ id description }} {PAGE} }} }}"
            );
            let found = self.nodes(&query, json!({ "ids": ids, "first": 50 }), "/issues", false)?;
            descriptions.extend(
                found
                    .into_iter()
                    .map(|issue| (text(&issue["id"]).to_owned(), issue["description"].clone())),
            );
        }
        Ok(descriptions)
    }

    /// The issues that entered and left `stream` since its last marker, which holds its members.
    /// `source` is the field that says which stream an event is from.
    fn membership<'i>(
        &self,
        stream: &str,
        source: (&str, Value),
        marker: Option<&Value>,
        issues: impl Iterator<Item = &'i Value>,
        filter: Value,
        now: Timestamp,
    ) -> Result<Polled, String> {
        let issues: BTreeMap<String, &Value> = issues
            .map(|issue| (text(&issue["id"]).to_string(), issue))
            .collect();
        let members: BTreeMap<String, Value> = issues
            .iter()
            .map(|(id, issue)| (id.clone(), member(issue)))
            .collect();
        let before: BTreeMap<String, Value> = marker
            .and_then(|marker| marker["members"].as_array())
            .into_iter()
            .flatten()
            .map(|member| {
                let mut member = member.clone();
                // A member stored before events carried `project_id`.
                if member.get("project_id").is_none() {
                    member["project_id"] = Value::Null;
                }
                (text(&member["linear_id"]).to_string(), member)
            })
            .collect();
        let baseline = marker.is_none();
        let version = marker.map_or(0, |marker| {
            marker["position"].as_u64().unwrap_or_default() + 1
        });
        let entered: Vec<&Value> = members
            .iter()
            .filter(|(id, _)| !before.contains_key(*id))
            .map(|(_, member)| member)
            .collect();
        let left: Vec<&Value> = before
            .iter()
            .filter(|(id, _)| !members.contains_key(*id))
            .map(|(_, member)| member)
            .collect();
        // A marker from before the intake kept filters has none to compare.
        let refiltered = marker
            .and_then(|marker| marker.get("filter"))
            .is_some_and(|before| *before != filter);
        // A filter change feeds only the view's pool triggers that backfill: a pool requests no task.
        let refill: Vec<(&str, &Trigger)> = match refiltered {
            true => self
                .triggers
                .iter()
                .filter(|(_, trigger)| {
                    trigger.pool.is_some()
                        && trigger.backfill == Some(true)
                        && trigger.view.as_ref().is_some_and(|view| source.1 == *view)
                })
                .copied()
                .collect(),
            false => self.triggers.clone(),
        };
        let publishes = !refiltered || !refill.is_empty();
        let ids: Vec<&str> = match publishes {
            true => entered
                .iter()
                .map(|member| text(&member["linear_id"]))
                .collect(),
            false => Vec::new(),
        };
        let descriptions = self.descriptions(&ids)?;
        let moved = entered
            .iter()
            .map(|member| (ENTERED, *member))
            .chain(left.iter().map(|member| (LEFT, *member)))
            .filter(|_| publishes)
            .map(|(kind, member)| {
                let mut data = member.clone();
                if let Some(issue) = issues.get(text(&member["linear_id"])) {
                    stamp(&mut data, issue);
                }
                if let Some(description) = descriptions.get(text(&member["linear_id"])) {
                    super::description::set(&mut data, description);
                }
                data[source.0] = source.1.clone();
                data["time"] = json!(now.to_string());
                let name = format!("{stream}:{version}:{}:{kind}", text(&member["linear_id"]));
                event(&refill, kind, &name, data, baseline)
            });
        let mut events: Vec<Message> = moved.collect::<Result<_, _>>()?;
        if refiltered {
            let pools: BTreeSet<&str> = refill
                .iter()
                .filter_map(|(_, trigger)| trigger.pool.as_deref())
                .collect();
            events.push(view_changed(stream, version, now, &entered, &left, pools));
        }
        let unfiltered = marker.is_some_and(|marker| marker.get("filter").is_none());
        let changed = baseline || refiltered || unfiltered || members != before;
        Ok(Polled {
            stream: stream.into(),
            events,
            marker: json!({
                "stream": stream,
                "position": if changed { version } else { version - 1 },
                "members": members.into_values().collect::<Vec<_>>(),
                "filter": filter,
            }),
        })
    }

    /// Issues created, state changes and the edits of `watched` issues since the stream's position,
    /// the last `updatedAt` seen.
    fn issues(
        &self,
        marker: Option<&Value>,
        watched: &BTreeMap<&str, Timestamp>,
    ) -> Result<Polled, String> {
        let since = marker.and_then(|marker| marker["position"].as_str());
        let fragment = blocking(self.closes);
        let query = format!(
            "query Issues($filter: IssueFilter, $first: Int!, $after: String) {{ \
             issues(filter: $filter, first: $first, after: $after, orderBy: updatedAt, \
             includeArchived: true) {{ nodes {{ \
             ...issue {LABELS} description history(first: 50, orderBy: createdAt) {{ nodes {{ id createdAt \
             fromState {{ name }} toState {{ name type }} fromTeam {{ key }} toTeam {{ key }} \
             actor {{ displayName }} {EDITS} }} }} previousIdentifiers \
             {fragment} relations(first: 20) {{ nodes {{ type relatedIssue {{ id identifier }} }} }} }} {PAGE} }} }} {ISSUE}"
        );
        let issues = self.nodes(&query, page(since, "updatedAt"), "/issues", since.is_some())?;
        let mut events = Vec::new();
        for issue in &issues {
            if after(since, &issue["createdAt"]) {
                let mut data = described(issue);
                data["actor"] = issue["creator"]["displayName"].clone();
                set_blockers(&mut data, issue, self.closes);
                data["time"] = issue["createdAt"].clone();
                let name = format!("linear:issue:{}:created", text(&issue["id"]));
                events.push(self.message(CREATED, &name, data, since.is_none())?);
            }
            let changes = issue["history"]["nodes"].as_array().into_iter().flatten();
            for change in changes.filter(|change| {
                change["fromState"].is_object()
                    && change["toState"].is_object()
                    && after(since, &change["createdAt"])
            }) {
                let mut data = described(issue);
                data["linear_id"] = change["id"].clone();
                data["from"] = change["fromState"]["name"].clone();
                data["to"] = change["toState"]["name"].clone();
                data["to_type"] = change["toState"]["type"].clone();
                data["duplicate_of"] = duplicate_of(issue);
                data["actor"] = change["actor"]["displayName"].clone();
                set_blockers(&mut data, issue, self.closes);
                data["time"] = change["createdAt"].clone();
                let name = format!("linear:history:{}", text(&change["id"]));
                events.push(self.message(STATE_CHANGED, &name, data, since.is_none())?);
            }
            events.extend(self.moved(issue, since, watched)?);
            let Some(watched) = watched.get(text(&issue["identifier"])) else {
                continue;
            };
            let changes = issue["history"]["nodes"].as_array().into_iter().flatten();
            for change in changes.filter(|change| {
                let time = change["createdAt"].as_str();
                after(since, &change["createdAt"])
                    && time
                        .and_then(|time| time.parse::<Timestamp>().ok())
                        .is_none_or(|time| time >= *watched)
            }) {
                let changed = edited(change);
                if changed.is_empty() {
                    continue;
                }
                let mut data = fields(issue);
                data["linear_id"] = change["id"].clone();
                if changed.contains(&"title") {
                    data["title"] = change["toTitle"].clone();
                }
                data["description"] = match changed.contains(&"description") {
                    true => excerpt(&issue["description"]),
                    false => Value::Null,
                };
                data["changed"] = json!(changed);
                data["actor"] = change["actor"]["displayName"].clone();
                data["time"] = change["createdAt"].clone();
                let name = format!("linear:history:{}:updated", text(&change["id"]));
                events.push(self.message(UPDATED, &name, data, since.is_none())?);
            }
        }
        // A blocker that closes, or whose release completes, changes the issues it blocks, which
        // Linear does not update.
        let released = match (self.closes, since) {
            (BlockerCloses::Released, Some(since)) => {
                self.nodes(RELEASED, released(since), "/issues", true)?
            }
            _ => Vec::new(),
        };
        let blocks = |issue: &Value| -> Vec<String> {
            let relations = issue["relations"]["nodes"].as_array().into_iter().flatten();
            relations
                .filter(|relation| relation["type"] == "blocks")
                .map(|relation| text(&relation["relatedIssue"]["id"]).to_owned())
                .collect()
        };
        // Each blocker, the issue it blocks, when it changed and the change's name.
        let mut blocking: Vec<(&Value, String, Value, String)> = Vec::new();
        for issue in &issues {
            let updated = &issue["updatedAt"];
            for id in blocks(issue) {
                let change = text(updated).to_owned();
                blocking.push((issue, id, updated.clone(), change));
            }
        }
        for issue in &released {
            let releases = issue["releases"]["nodes"].as_array().into_iter().flatten();
            for release in releases.filter(|release| after(since, &release["completedAt"])) {
                let completed = &release["completedAt"];
                for id in blocks(issue) {
                    let change = format!("release:{}:{}", text(&release["id"]), text(completed));
                    blocking.push((issue, id, completed.clone(), change));
                }
            }
        }
        let ids: Vec<&str> = blocking.iter().map(|(_, id, ..)| id.as_str()).collect();
        let mut blocked = BTreeMap::new();
        for ids in ids.chunks(50) {
            let query = format!(
                "query Blocked($ids: [ID!], $first: Int!) {{ \
                 issues(filter: {{ id: {{ in: $ids }} }}, first: $first) {{ nodes {{ \
                 ...issue {LABELS} description {fragment} }} {PAGE} }} }} {ISSUE}"
            );
            let found = self.nodes(&query, json!({ "ids": ids, "first": 50 }), "/issues", false)?;
            blocked.extend(
                found
                    .into_iter()
                    .map(|issue| (text(&issue["id"]).to_owned(), issue)),
            );
        }
        for (blocker, id, time, change) in blocking {
            let Some(issue) = blocked.get(&id) else {
                continue;
            };
            let mut data = described(issue);
            set_blockers(&mut data, issue, self.closes);
            data["blocker"] = blocker["identifier"].clone();
            data["time"] = time;
            let name = format!("linear:blockers:{id}:{}:{change}", text(&blocker["id"]));
            events.push(self.message(BLOCKERS, &name, data, since.is_none())?);
        }
        // A completed release leaves the position alone: an issue update older than it may still
        // be unread. The next poll reads the release again, and the log keeps one message per id.
        Ok(polled(ISSUES, events, &issues, "updatedAt", since))
    }

    /// One `linear.issue.updated` per history entry that moved `issue` out of a team while a task
    /// watched it under that team's identifier, which `previousIdentifiers` keeps.
    fn moved(
        &self,
        issue: &Value,
        since: Option<&str>,
        watched: &BTreeMap<&str, Timestamp>,
    ) -> Result<Vec<Message>, String> {
        let previous: Vec<&str> = issue["previousIdentifiers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect();
        let mut events = Vec::new();
        let changes = issue["history"]["nodes"].as_array().into_iter().flatten();
        for change in changes.filter(|change| {
            change["fromTeam"].is_object()
                && change["toTeam"].is_object()
                && after(since, &change["createdAt"])
        }) {
            let team = format!("{}-", text(&change["fromTeam"]["key"]));
            let time = change["createdAt"]
                .as_str()
                .and_then(|time| time.parse().ok());
            let Some(old) = previous.iter().rev().find(|old| {
                old.starts_with(&team)
                    && watched
                        .get(*old)
                        .is_some_and(|since| time.is_none_or(|time: Timestamp| time >= *since))
            }) else {
                continue;
            };
            let mut data = fields(issue);
            data["linear_id"] = change["id"].clone();
            data["changed"] = json!(["identifier"]);
            data["previous_issue"] = json!(old);
            data["description"] = Value::Null;
            data["actor"] = change["actor"]["displayName"].clone();
            data["time"] = change["createdAt"].clone();
            let name = format!("linear:history:{}:moved", text(&change["id"]));
            events.push(self.message(UPDATED, &name, data, since.is_none())?);
        }
        Ok(events)
    }

    /// Comments created since the stream's position, the last `createdAt` seen.
    fn comments(&self, marker: Option<&Value>) -> Result<Polled, String> {
        let since = marker.and_then(|marker| marker["position"].as_str());
        let query = format!(
            "query Comments($filter: CommentFilter, $first: Int!, $after: String) {{ \
             comments(filter: $filter, first: $first, after: $after, orderBy: createdAt) {{ nodes {{ \
             id body url createdAt user {{ displayName }} issue {{ ...issue {LABELS} }} }} {PAGE} }} }} {ISSUE}"
        );
        let comments = self.nodes(
            &query,
            page(since, "createdAt"),
            "/comments",
            since.is_some(),
        )?;
        let mut events = Vec::new();
        // A comment on a project update or a document has no issue.
        for comment in comments
            .iter()
            .filter(|comment| comment["issue"].is_object() && after(since, &comment["createdAt"]))
        {
            let mut data = fields(&comment["issue"]);
            data["linear_id"] = comment["id"].clone();
            data["url"] = comment["url"].clone();
            data["body"] = comment["body"].clone();
            data["actor"] = comment["user"]["displayName"].clone();
            data["time"] = comment["createdAt"].clone();
            let name = format!("linear:comment:{}", text(&comment["id"]));
            events.push(self.message(COMMENTED, &name, data, since.is_none())?);
        }
        Ok(polled(COMMENTS, events, &comments, "createdAt", since))
    }

    /// A Linear event, with the triggers it matches.
    fn message(
        &self,
        kind: &str,
        name: &str,
        data: Value,
        baseline: bool,
    ) -> Result<Message, String> {
        event(&self.triggers, kind, name, data, baseline)
    }

    /// The nodes of the connection at `path`, every page or only the first.
    fn nodes(
        &self,
        query: &str,
        variables: Value,
        path: &str,
        all: bool,
    ) -> Result<Vec<Value>, String> {
        let pages = self.pages(query, variables, path, all)?;
        Ok(pages
            .iter()
            .flat_map(|page| connection_nodes(page, path))
            .cloned()
            .collect())
    }

    /// The data of each page of the connection at `path`, every page or only the first.
    fn pages(
        &self,
        query: &str,
        mut variables: Value,
        path: &str,
        all: bool,
    ) -> Result<Vec<Value>, String> {
        let mut pages = Vec::new();
        loop {
            let data = graphql(&self.key, query, &variables)?;
            let next = data
                .pointer(path)
                .ok_or_else(|| format!("Linear answered no {path}"))?["pageInfo"]
                .clone();
            pages.push(data);
            if !all || next["hasNextPage"] != true {
                return Ok(pages);
            }
            variables["after"] = next["endCursor"].clone();
        }
    }
}

/// A Linear event, with the triggers it matches.
pub(super) fn event(
    triggers: &[(&str, &Trigger)],
    kind: &str,
    name: &str,
    mut data: Value,
    baseline: bool,
) -> Result<Message, String> {
    let raw = data["time"].as_str().unwrap_or_default();
    let time: Timestamp = raw
        .parse()
        .map_err(|error| format!("Linear time `{raw}`: {error}"))?;
    data["baseline"] = json!(baseline);
    data["triggers"] = json!(matching(triggers, kind, &data, baseline));
    let subject = data["issue"].as_str().unwrap_or_default().to_string();
    let url = data["url"].as_str().unwrap_or_default().to_string();
    Ok(Message::new(kind, data)
        .id(id(name))
        .subject(subject)
        .time(time)
        .link("issue", &url))
}

pub(super) fn matching<'a>(
    triggers: &[(&'a str, &Trigger)],
    kind: &str,
    data: &Value,
    baseline: bool,
) -> Vec<&'a str> {
    let filtered = |trigger: &Trigger| {
        let state = data.get("to").unwrap_or(&data["state"]);
        trigger
            .filter
            .iter()
            .flatten()
            .all(|(field, value)| match field.as_str() {
                "team" => data["team"] == *value,
                "project" => data["project"] == *value || data["project_id"] == *value,
                "state" => *state == *value,
                "label" => data["labels"]
                    .as_array()
                    .is_some_and(|labels| labels.iter().any(|label| label == value)),
                _ => false,
            })
    };
    triggers
        .iter()
        .filter(|(_, trigger)| {
            format!("linear.{}", trigger.on) == kind
                && trigger
                    .view
                    .as_deref()
                    .is_none_or(|view| data["view"] == view)
                // Linear applied a project trigger's filter, which its stream names.
                && match trigger.project {
                    Some(_) => stream(trigger).is_some_and(|stream| data["stream"] == stream),
                    None => filtered(trigger),
                }
                && (!baseline || trigger.backfill == Some(true))
        })
        .map(|(name, _)| *name)
        .collect()
}

/// The variables of a time stream's query: its first page on a baseline, every node at or after
/// `since` otherwise. Linear compares to the millisecond, so `gte` rereads the last node.
fn page(since: Option<&str>, field: &str) -> Value {
    match since {
        None => json!({ "first": FIRST, "filter": null }),
        Some(since) => json!({ "first": 100, "filter": { field: { "gte": since } } }),
    }
}

fn after(since: Option<&str>, time: &Value) -> bool {
    let parse = |raw: &str| raw.parse::<Timestamp>().ok();
    let time = time.as_str().and_then(parse);
    since
        .and_then(parse)
        .is_none_or(|since| time.is_none_or(|time| time >= since))
}

/// A time stream's poll: its events oldest first, and its position, the latest `field` of
/// `nodes`. A first page with nothing means Linear holds none yet, so the stream starts at 1970.
/// The marker lists the events at or after that position, which the next poll reads again.
fn polled(
    stream: &str,
    mut events: Vec<Message>,
    nodes: &[Value],
    field: &str,
    since: Option<&str>,
) -> Polled {
    events.sort_by_key(|event| event.time);
    let latest = nodes
        .iter()
        .filter_map(|node| node[field].as_str())
        .chain(since)
        .filter_map(|raw| Some((raw.parse::<Timestamp>().ok()?, raw)))
        .max()
        .map_or_else(
            || Timestamp::UNIX_EPOCH.to_string(),
            |(_, raw)| raw.to_string(),
        );
    let position = latest.parse::<Timestamp>().ok();
    // A completed release's event can be past the position, so the next poll reads it again too.
    let seen: Vec<String> = events
        .iter()
        .filter(|event| position.is_some_and(|position| event.time >= position))
        .map(|event| event.id.to_string())
        .collect();
    Polled {
        stream: stream.into(),
        events,
        marker: json!({ "stream": stream, "position": latest, "seen": seen }),
    }
}

/// A view whose filter changed: the issues the change brought in and took out, and `pools`, those
/// of the view's backfill pool triggers, which alone heard them as `issue.entered` and `issue.left`.
fn view_changed(
    stream: &str,
    version: u64,
    now: Timestamp,
    entered: &[&Value],
    left: &[&Value],
    pools: BTreeSet<&str>,
) -> Message {
    let view = stream.trim_start_matches("linear.view:");
    let issues = |members: &[&Value]| -> Vec<Value> {
        members
            .iter()
            .map(|member| member["issue"].clone())
            .collect()
    };
    let data = json!({
        "view": view,
        "entered": issues(entered),
        "left": issues(left),
        "pools": pools,
        "time": now.to_string(),
        "baseline": false,
        "triggers": [],
    });
    Message::new(VIEW_CHANGED, data)
        .id(id(&format!("{stream}:{version}:changed")))
        .subject(view)
        .time(now)
}

fn marker_message(stream: &str, marker: &Value) -> Message {
    let position = &marker["position"];
    let position = position
        .as_str()
        .map_or(position.to_string(), str::to_owned);
    let name = format!("{BASELINE}:{stream}:{position}:{}", marker["seen"]);
    Message::new(BASELINE, marker.clone())
        .id(id(&name))
        .subject(stream)
}

/// The marker a poll stopped by a crash would have published: `events` are what it published,
/// oldest first. Polling on from it never rebuilds those events, nor reuses their view position.
fn recover(marker: &Value, events: &[Message]) -> Value {
    let mut marker = marker.clone();
    if let Some(before) = marker["members"].as_array() {
        let mut members: BTreeMap<String, Value> = before
            .iter()
            .map(|member| (text(&member["linear_id"]).to_string(), member.clone()))
            .collect();
        for event in events
            .iter()
            .filter(|event| [ENTERED, LEFT].contains(&event.kind.as_str()))
        {
            let mut member = event.data.clone();
            let fields = member.as_object_mut().expect("an object");
            for field in [
                "view",
                "stream",
                "time",
                "baseline",
                "triggers",
                "issue_description",
            ] {
                fields.remove(field);
            }
            let id = text(&member["linear_id"]).to_string();
            if event.kind == ENTERED {
                members.insert(id, member);
            } else {
                members.remove(&id);
            }
        }
        marker["position"] = json!(marker["position"].as_u64().unwrap_or_default() + 1);
        marker["members"] = json!(members.into_values().collect::<Vec<_>>());
        return marker;
    }
    // The position stays: a release's event can be newer than an issue update the poll had not
    // read yet. The next poll reads the published events again and skips them.
    let mut seen: Vec<Value> = marker["seen"].as_array().cloned().unwrap_or_default();
    seen.extend(events.iter().map(|event| json!(event.id.to_string())));
    marker["seen"] = json!(seen);
    marker
}

/// The nodes of the connection at `path` in one page's data.
fn connection_nodes<'a>(page: &'a Value, path: &str) -> impl Iterator<Item = &'a Value> {
    page.pointer(path)
        .and_then(|connection| connection["nodes"].as_array())
        .into_iter()
        .flatten()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn view_stream(view: &str) -> String {
    format!("linear.view:{view}")
}

/// The membership stream `trigger` reads, if any. A project's names its filter in one spelling, so
/// triggers with the same filter share it and another filter keeps its own members.
fn stream(trigger: &Trigger) -> Option<String> {
    if let Some(view) = &trigger.view {
        return Some(view_stream(view));
    }
    let project = trigger.project.as_deref()?;
    let filter: BTreeMap<&str, Value> = trigger
        .filter
        .iter()
        .flatten()
        .map(|(key, value)| {
            let value = match value {
                FilterValue::One(value) if key == "state" => json!([value]),
                FilterValue::One(value) => json!(value.to_lowercase()),
                FilterValue::Any(values) => json!(values.iter().collect::<BTreeSet<_>>()),
            };
            (key.as_str(), value)
        })
        .collect();
    Some(match filter.is_empty() {
        true => format!("{PROJECT}{project}"),
        false => format!("{PROJECT}{project}:{}", json!(filter)),
    })
}

/// Linear's `IssueFilter` for a project trigger's filter; null without one.
fn issue_filter(filter: &Value) -> Value {
    if filter.is_null() {
        return Value::Null;
    }
    let mut issues = json!({});
    if let Some(assignee) = filter["assignee"].as_str() {
        issues["assignee"] = match assignee.contains('@') {
            true => json!({ "email": { "eqIgnoreCase": assignee } }),
            false => json!({ "id": { "eq": assignee } }),
        };
    }
    if filter["state"].is_array() {
        issues["state"] = json!({ "type": { "in": filter["state"] } });
    }
    issues
}

/// The fields of an issue of a view or project: those every event carries, and its place in its
/// project, null without one.
fn member(issue: &Value) -> Value {
    let mut member = fields(issue);
    // A marker keeps its members unchanged while only their times move.
    if let Some(member) = member.as_object_mut() {
        member.remove("created");
        member.remove("updated");
    }
    let milestone = &issue["projectMilestone"];
    member["order"] = match issue["project"]["id"].is_string() {
        false => Value::Null,
        true => json!({
            "project_id": issue["project"]["id"],
            "milestone": milestone.is_object().then(|| json!({
                "id": milestone["id"],
                "sort_order": milestone["sortOrder"],
                "target_date": milestone["targetDate"],
            })),
            "sort_order": issue["sortOrder"],
        }),
    };
    member
}

/// The fields every Linear event carries about its issue.
fn fields(issue: &Value) -> Value {
    let labels: Vec<&Value> = issue["labels"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|label| &label["name"])
        .collect();
    let mut fields = json!({
        "issue": issue["identifier"],
        "linear_id": issue["id"],
        "title": issue["title"],
        "url": issue["url"],
        "team": issue["team"]["key"],
        "project": issue["project"]["name"],
        "project_id": issue["project"]["id"],
        "state": issue["state"]["name"],
        "labels": labels,
    });
    stamp(&mut fields, issue);
    fields
}

/// Copies the issue's `createdAt` and `updatedAt` into `data` as `created` and `updated`, when
/// Linear sent them.
fn stamp(data: &mut Value, issue: &Value) {
    for (field, from) in [("created", "createdAt"), ("updated", "updatedAt")] {
        if let Some(at) = issue[from].as_str() {
            data[field] = json!(at);
        }
    }
}

/// `fields` and the issue's description, for the events that can start a task. An edit or a
/// comment wakes a task that already has it.
fn described(issue: &Value) -> Value {
    let mut fields = fields(issue);
    super::description::set(&mut fields, &issue["description"]);
    fields
}

/// The issue fields the history entry `change` edits, of title, description, labels, assignee and
/// priority.
fn edited(change: &Value) -> Vec<&'static str> {
    let differs = |from: &str, to: &str| {
        !(change[from].is_null() && change[to].is_null()) && change[from] != change[to]
    };
    let any = |field: &str| change[field].as_array().is_some_and(|ids| !ids.is_empty());
    [
        (
            "title",
            change["toTitle"].is_string() && differs("fromTitle", "toTitle"),
        ),
        ("description", change["updatedDescription"] == true),
        ("labels", any("addedLabelIds") || any("removedLabelIds")),
        ("assignee", differs("fromAssigneeId", "toAssigneeId")),
        ("priority", differs("fromPriority", "toPriority")),
    ]
    .into_iter()
    .filter(|(_, changed)| *changed)
    .map(|(field, _)| field)
    .collect()
}

/// The first `EXCERPT` characters of a description, with an ellipsis when cut; null without one.
fn excerpt(description: &Value) -> Value {
    let Some(description) = description.as_str() else {
        return Value::Null;
    };
    let description = description.trim();
    let mut cut: String = description.chars().take(EXCERPT).collect();
    if cut.len() < description.len() {
        cut = format!("{}…", cut.trim_end());
    }
    json!(cut)
}

/// The identifier of the issue `issue` duplicates, as its `duplicate` relation names it, if any.
fn duplicate_of(issue: &Value) -> Value {
    issue["relations"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|relation| relation["type"] == "duplicate")
        .map_or(Value::Null, |relation| {
            relation["relatedIssue"]["identifier"].clone()
        })
}

/// Fills each stream with its newest marker, read back newest first, and returns the events of
/// each stream published after that marker, oldest first: those of a poll a crash stopped.
fn resume(
    bus: &dyn Log,
    streams: &mut BTreeMap<String, Option<Value>>,
) -> log::Result<BTreeMap<String, Vec<Message>>> {
    let mut after: BTreeMap<String, Vec<Message>> = BTreeMap::new();
    let mut before = None;
    // shortcut: reads back to each stream's newest marker, once per start; a stored cursor would
    // make this constant once the output is large.
    while streams.values().any(Option::is_none) {
        let page = bus.messages(OUTPUT, before, 500)?;
        let Some(oldest) = page.last() else {
            break;
        };
        before = Some(oldest.seq);
        for stored in &page {
            let message = &stored.message;
            // A delivery does not move a stream's position, so it is no part of a stopped poll.
            if message.data.get("delivery").is_some() {
                continue;
            }
            let stream = match message.kind.as_str() {
                BASELINE => text(&message.data["stream"]).to_string(),
                ENTERED | LEFT => match message.data["stream"].as_str() {
                    Some(stream) => stream.to_string(),
                    None => view_stream(text(&message.data["view"])),
                },
                CREATED | STATE_CHANGED | BLOCKERS | UPDATED => ISSUES.to_string(),
                COMMENTED => COMMENTS.to_string(),
                _ => continue,
            };
            let Some(marker @ None) = streams.get_mut(&stream) else {
                continue;
            };
            if message.kind == BASELINE {
                *marker = Some(message.data.clone());
            } else {
                after.entry(stream).or_default().insert(0, message.clone());
            }
        }
    }
    Ok(after)
}

/// The name of the state Linear issue `issue`, such as ENG-7, is in now; none without a key.
pub fn state(issue: &str) -> Option<Result<String, String>> {
    let key = std::env::var(KEY).ok().filter(|key| !key.is_empty())?;
    let query = "query State($id: String!) { issue(id: $id) { state { name } } }";
    Some(
        graphql(&key, query, &json!({ "id": issue })).and_then(|data| {
            data.pointer("/issue/state/name")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("Linear answered no state for {issue}"))
        }),
    )
}

/// One query to Linear's GraphQL API. The key goes to `curl` on its standard input, so that it
/// never shows in a process list, and `--disable` keeps a `.curlrc` from tracing it.
pub(super) fn graphql(key: &str, query: &str, variables: &Value) -> Result<Value, String> {
    let operation = query.split(['(', ' ']).nth(1).unwrap_or("query");
    let body = json!({ "query": query, "variables": variables }).to_string();
    let child = Command::new("curl")
        .args([
            "--disable",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "10",
            "--max-time",
            "60",
            "--fail-with-body",
            "--config",
            "-",
        ])
        .args([
            "--header",
            "Content-Type: application/json",
            "--data-binary",
        ])
        .arg(&body)
        .arg(ENDPOINT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Linear {operation}: curl: {error}"))?;
    let escaped = key.replace('\\', "\\\\").replace('"', "\\\"");
    let config = format!("header = \"Authorization: {escaped}\"\n");
    let output = fed(child, config.as_bytes())
        .map_err(|error| format!("Linear {operation}: curl: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let error = format!("{} {}", stderr.trim(), stdout.trim());
        return Err(format!(
            "Linear {operation} failed: {}",
            error.replace(key, "<LINEAR_API_KEY>")
        ));
    }
    let answer: Value =
        serde_json::from_str(&stdout).map_err(|error| format!("Linear {operation}: {error}"))?;
    if let Some(errors) = answer["errors"].as_array() {
        let messages: Vec<&str> = errors
            .iter()
            .filter_map(|error| error["message"].as_str())
            .collect();
        return Err(format!(
            "Linear {operation} failed: {}",
            messages.join("; ").replace(key, "<LINEAR_API_KEY>")
        ));
    }
    Ok(answer["data"].clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::fuzz::json_value;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn an_issue_of_any_shape_gives_its_fields_without_panicking(issue in json_value()) {
            member(&issue);
            edited(&issue);
            excerpt(&issue);
            excerpt(&issue["description"]);
        }

        #[test]
        fn any_time_is_compared_without_panicking(since in proptest::option::of("\\PC{0,40}"), time in json_value()) {
            after(since.as_deref(), &time);
            page(since.as_deref(), "updatedAt");
        }
    }
}
