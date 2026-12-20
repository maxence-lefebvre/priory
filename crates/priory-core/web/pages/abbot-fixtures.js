// An abbot's panel and journal notes, for the Abbot page's tests and stories.
export const HOSTILE = '<img src=x onerror="alert(1)">';
// The desk appends an ask's options to its question as JSON; the asks listing carries them as a list.
export const ASK = { kind: "ask", id: 4, task: 1, key: "schedule:standup@2026-12-18T06:00:00Z", step: "implement", what: 'Post the summary to the team channel? ["post","skip"]', since: "2026-12-18T06:05:00Z" };
export const LISTED = { id: 4, task: 1, key: ASK.key, step: "implement", state: "open", revision: 2, since: ASK.since, question: "Post the summary to the team channel?", options: ["post", "skip"], recommendation: null, dismissable: true };
export const CLOSED = { id: 3, key: "schedule:standup@2026-12-17T06:00:00Z", state: "done", since: "2026-12-17T06:30:00Z", title: "Standup", tldr: HOSTILE };
export const STANDUP = { trigger: "standup", source: "schedule", on: null, workflow: "day", when: "Weekdays at 07:00", next: "2026-12-21T06:00:00Z", held: false, paused: false, journal: true };
export const FULL = { id: "bonjour", name: "Bonjour", avatar: null, description: "Runs the morning standup.", lane: "me/standup", agent: "bonjour", needs: [ASK], closed: [CLOSED], closed_count: 3, automations: [STANDUP] };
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
