// What the stories of a teammate's pull request read: a pull request no task holds, its
// description, its guide, none yet, the daemon's usage, and its review, with the three ends GitHub
// takes from the login octocat.
import { DIFF, FILES, HEAD, ago, hunks } from "./ReviewFixtures.jsx";

export const ID = "acme/shop/212";
const URL = "https://github.com/acme/shop/pull/212";
export const PULL = { repo: "acme/shop", number: 212, url: URL, task: null, read: "ready", title: "Retry failed invoice emails with backoff", author: "sam-teammate", state: "open", onto: "main", branch: "retry-emails", head: HEAD, updated_at: ago(2), diff: DIFF };
export const DESCRIPTION = { repo: "acme/shop", number: 212, title: PULL.title, url: URL, state: "ready", source: "github", body: "Failed invoice emails retry three times, five seconds apart.", cut: false, head: HEAD, at: ago(2) };
const OPEN = { open: true };
export const NO_GUIDE = { state: "none", head: HEAD, reason: "no guide was asked for at this head", model: "haiku", video: { state: "none", reason: "no factory names a video tool" } };
const USAGE = { accounts: [{ account: "default", api: false, windows: [{ window: "five_hour", used: 41, at: ago(1), resets_at: null, pace: null, cap: { ceiling: 80, when: null, applies: true }, state: "fresh" }] }] };
export const PULL_REVIEW = { state: "ready", repo: "acme/shop", pull_request: 212, head: HEAD, diff_reason: null, login: "octocat", drafts: [], held: null, sent: [], waits: null, caps: { drafts: 200, text: 4096, review: 60000 }, author: "sam-teammate", pull_state: "open", ends: { comment: OPEN, approve: OPEN, request_changes: OPEN, merges: null } };
export const pullRoutes = (head = PULL, more = {}) => ({
  [`GET /api/pulls/${ID}`]: head,
  [`GET /api/pulls/${ID}/files`]: FILES,
  [`GET /api/pulls/${ID}/diff`]: hunks,
  [`GET /api/pulls/${ID}/description`]: DESCRIPTION,
  [`GET /api/pulls/${ID}/review`]: PULL_REVIEW,
  [`GET /api/pulls/${ID}/guide`]: NO_GUIDE,
  "GET /api/usage": USAGE,
  ...more,
});
