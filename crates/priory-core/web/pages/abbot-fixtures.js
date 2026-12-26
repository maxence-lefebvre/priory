// An abbot's panel and journal notes, for the Abbot page's tests and stories.
export const HOSTILE = '<img src=x onerror="alert(1)">';
// The desk appends an ask's options to its question as JSON; the asks listing carries them as a list.
export const ASK = { kind: "ask", id: 4, task: 1, key: "schedule:standup@2026-12-18T06:00:00Z", step: "implement", what: 'Post the summary to the team channel? ["post","skip"]', since: "2026-12-18T06:05:00Z" };
export const LISTED = { id: 4, task: 1, key: ASK.key, step: "implement", state: "open", revision: 2, since: ASK.since, question: "Post the summary to the team channel?", options: ["post", "skip"], recommendation: null, dismissable: true };
export const CLOSED = { id: 3, key: "schedule:standup@2026-12-17T06:00:00Z", state: "done", since: "2026-12-17T06:30:00Z", title: "Standup", tldr: HOSTILE };
export const STANDUP = { trigger: "standup", source: "schedule", on: null, workflow: "day", when: "Weekdays at 07:00", next: "2026-12-21T06:00:00Z", held: false, paused: false, journal: true };
export const FULL = { id: "bonjour", name: "Bonjour", avatar: null, description: "Runs the morning standup.", lane: "me/standup", agent: "bonjour", journal: "abbot-bonjour", needs: [ASK], closed: [CLOSED], closed_count: 3, automations: [STANDUP] };
export const EMPTY = { ...FULL, description: null, needs: [], closed: [], closed_count: 0, automations: [] };

/** Its journal's notes, newest first, as `GET /api/journals/abbot-bonjour?kind=said` pages them. */
export const SAID = [
  { id: "j9", kind: "said", body: HOSTILE, task: "schedule:standup@2026-12-18T06:00:00Z", task_id: 1, runner: null, count: 1, written: "2026-12-18T06:04:00Z" },
  { id: "j8", kind: "said", body: "Yesterday's standup went out at 07:02.", task: "schedule:standup@2026-12-17T06:00:00Z", task_id: 3, runner: null, count: 1, written: "2026-12-17T06:20:00Z" },
];

/** A note whose body is an object, as an agent may write one. */
export const SAID_OBJECT = { id: "j7", kind: "said", body: { text: "The digest is shorter now.", lines: 12 }, task: "abbot:bonjour", task_id: 5, runner: null, count: 1, written: "2026-12-16T08:00:00Z" };

/** The person's messages, as `GET /api/journals/abbot-bonjour?kind=heard` pages them. */
export const HEARD = [
  { id: "h2", kind: "heard", body: "Keep tomorrow's standup to three lines.", task: "", task_id: null, runner: null, count: 1, written: "2026-12-18T06:10:00Z" },
];

/** An avatar as abbots usually draw one: a 64 by 64 viewBox, with no width or height. */
export const AVATAR_SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#2f6f73"/><circle cx="32" cy="27" r="11" fill="#f2efe6"/><path d="M14 56c3-11 10-16 18-16s15 5 18 16z" fill="#f2efe6"/></svg>';

/** Three abbots on the rail: one with an avatar, one whose avatar does not draw, one with none. */
export const RAIL = [
  { id: "bonjour", name: "Bonjour", avatar: "/api/abbots/bonjour/avatar" },
  { id: "lookout", name: "Lookout", avatar: "/api/abbots/lookout/avatar" },
  { id: "scribe", name: "Scribe", avatar: null },
];

/** `hh:mm` today, local, as a stored moment, so the header says "since 04:31" on any day. */
const todayAt = (hhmm) => {
  const [hours, minutes] = hhmm.split(":").map(Number);
  const at = new Date();
  at.setHours(hours, minutes, 0, 0);
  return at.toISOString();
};

const UNCAPPED = { today: 0.84, day: null, hour: 0.12, burn: null, rate: null, workers: 0, unpriced: false };

/** An abbot asleep since its last wake ended, with no caps: its spend shows with no bar. */
export const ASLEEP = { ...EMPTY, state: "asleep", state_since: todayAt("04:31"), state_until: null, breaker: null, spend: UNCAPPED, workers: [], wakes: [], journal: "abbot-bonjour" };

/** An abbot awake at 82% of its day and 40% of its hour. */
export const NEAR_CAP = { ...FULL, state: "awake", state_since: todayAt("09:12"), state_until: null, breaker: null, spend: { today: 2.46, day: 3, hour: 0.4, burn: 1, rate: null, workers: 0, unpriced: false }, workers: [], wakes: [], journal: "abbot-bonjour" };

/** An abbot its breaker paused, with the breaker's ask open. */
export const PAUSED = { ...FULL, state: "paused", state_since: todayAt("03:12"), state_until: null, breaker: { ask: 4, task: 1 }, spend: { today: 1.6, day: 3, hour: 1.4, burn: 1, rate: null, workers: 0, unpriced: false }, workers: [], wakes: [], journal: "abbot-bonjour" };

/** An abbot on a view-only daemon, which serves no state, spend, workers or wakes. */
export const VIEW_ONLY = { ...FULL, state: null, state_since: null, state_until: null, breaker: null, spend: null, workers: null, wakes: null, journal: "abbot-bonjour" };

export const WORKERS = [
  { id: 21, key: "cli:rollback-api", title: "Roll back the API deploy from 08:50", workflow: "implement", state: "running", since: todayAt("09:14"), cost: 0.62 },
  { id: 22, key: "cli:flaky-login", title: "Check the login test on the rollback branch", workflow: "verify", state: "running", since: todayAt("09:20"), cost: 0.18 },
  { id: 19, key: "cli:disk-alert", title: HOSTILE, workflow: "implement", state: "done", since: todayAt("07:40"), cost: 0.31 },
];

export const WAKES = [
  { id: 20, key: "slack:alerts-981", at: todayAt("09:12"), state: "done", trigger: "alerts", source: "slack", what: "API 5xx rate over 2%", verdict: "act", cost: 0.21 },
  { id: 18, key: "abbot:bonjour", at: todayAt("08:55"), state: "done", trigger: "abbot-bonjour", source: "message", what: "Can you check the deploy?", verdict: "act", cost: 0.34 },
  { id: 17, key: "cloudwatch:disk-91", at: todayAt("07:30"), state: "done", trigger: "disk", source: "cloudwatch", what: "Disk 91% on the log volume", verdict: "act", cost: 0.09 },
  { id: 16, key: "schedule:nightly@2026-12-18T06:00:00Z", at: todayAt("06:00"), state: "done", trigger: "nightly", source: "schedule", what: "Nightly checks", verdict: "note", cost: 0.04 },
  { id: 15, key: "slack:alerts-977", at: todayAt("04:31"), state: "done", trigger: "alerts", source: "slack", what: null, verdict: "ignore", cost: 0.01 },
];

/** An abbot awake with two running workers, one ended, and five wakes. */
export const BUSY = { ...NEAR_CAP, spend: { ...NEAR_CAP.spend, today: 1.2, workers: 2 }, workers: WORKERS, wakes: WAKES };

/** Three projects: one with a plan part done, one whose plan is Markdown, one with no plan yet. */
export const PROJECTS = [
  { key: "admin", name: "Admin redesign", goal: "The new admin shell behind a flag by January 15.", source: { linear: "admin-redesign-1a2b" }, workers: { running: 1, max: 2 }, next_wake: todayAt("09:00"), journal: "abbot-bonjour.admin", progress: { done: 3, planned: 8 }, plan_text: null, next: [
    { id: "ENG-41", title: "Shell layout behind the admin flag", waits: "Running since 09:02" },
    { id: "ENG-42", title: "Move the users table to the new grid", waits: "Waits on ENG-41 merging" },
    { id: "ENG-45", title: HOSTILE, waits: null },
  ] },
  { key: "billing", name: "Billing export", goal: "Export invoices as CSV.", source: { label: "team=billing" }, workers: { running: 0, max: 1 }, next_wake: todayAt("08:30"), journal: "abbot-bonjour.billing", progress: null, plan_text: "First the schema, then the export job.", next: [] },
  { key: "docs", name: "Docs site", goal: "A searchable docs site.", source: { label: "team=docs" }, workers: { running: 0, max: null }, next_wake: todayAt("09:00"), journal: "abbot-bonjour.docs", progress: null, plan_text: null, next: [] },
];

/** A chief of staff: an awake abbot with workers, wakes and three projects. */
export const CHIEF = { ...BUSY, name: "Chief", description: "Runs the admin, billing and docs projects to done.", projects: PROJECTS };
