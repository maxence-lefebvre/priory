// An abbot's panel and journal notes, for the Abbot page's tests and stories.
export const HOSTILE = '<img src=x onerror="alert(1)">';
export const ASK = { kind: "ask", id: 4, task: 1, key: "schedule:standup@2026-12-18T06:00:00Z", step: "implement", what: "Post the summary to the team channel?", since: "2026-12-18T06:05:00Z" };
export const CLOSED = { id: 3, key: "schedule:standup@2026-12-17T06:00:00Z", state: "done", since: "2026-12-17T06:30:00Z", title: "Standup", tldr: HOSTILE };
export const STANDUP = { trigger: "standup", source: "schedule", on: null, workflow: "day", when: "Weekdays at 07:00", next: "2026-12-21T06:00:00Z", held: false, paused: false, journal: true };
export const FULL = { id: "bonjour", name: "Bonjour", avatar: null, description: "Runs the morning standup.", lane: "me/standup", agent: "bonjour", needs: [ASK], closed: [CLOSED], closed_count: 3, automations: [STANDUP] };
export const EMPTY = { ...FULL, description: null, needs: [], closed: [], closed_count: 0, automations: [] };

/** Its journal's notes, newest first, as `GET /api/journals/abbot-bonjour?kind=said` pages them. */
export const SAID = [
  { id: "j9", kind: "said", body: HOSTILE, task: "schedule:standup@2026-12-18T06:00:00Z", task_id: 1, runner: null, count: 1, written: "2026-12-18T06:04:00Z" },
  { id: "j8", kind: "said", body: "Yesterday's standup went out at 07:02.", task: "schedule:standup@2026-12-17T06:00:00Z", task_id: 3, runner: null, count: 1, written: "2026-12-17T06:20:00Z" },
];

/** An avatar as abbots usually draw one: a 64 by 64 viewBox, with no width or height. */
export const AVATAR_SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#2f6f73"/><circle cx="32" cy="27" r="11" fill="#f2efe6"/><path d="M14 56c3-11 10-16 18-16s15 5 18 16z" fill="#f2efe6"/></svg>';

/** Three abbots on the rail: one with an avatar, one whose avatar does not draw, one with none. */
export const RAIL = [
  { id: "bonjour", name: "Bonjour", avatar: "/api/abbots/bonjour/avatar" },
  { id: "lookout", name: "Lookout", avatar: "/api/abbots/lookout/avatar" },
  { id: "scribe", name: "Scribe", avatar: null },
];
