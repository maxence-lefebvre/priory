import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { history as address } from "../router.js";
import { ReviewPage } from "./Review.jsx";

// The review page's comments over a story's server: a task with two files, two screenshots and an
// open ask whose Merge runs a command, and the person's drafts on it. Writes are late, fail, or
// answer out of order in the stories that say so.
export const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
export const soon = (ms) => new Date(Date.now() + ms).toISOString();
export const HEAD = "a1f3c9e5";
export const PR = { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", title: "Retry failed invoice emails with backoff", state: "open", checks: [{ name: "test", conclusion: "success" }] };
export const DIFF = { state: "ready", source: "pull_request", fetched: { at: ago(2), age_s: 120, error: null }, onto: "main", base: "b1b1b1b1", head: HEAD, github: { head: HEAD, compared: true, differs: [] }, files: 2, added: 26, deleted: 1, binary: 0 };
const shotItem = (id, caption, more) => ({ id, run: 7, kind: "image", caption, commit_sha: HEAD, bytes: 1000, sha256: "0", created: ago(30), approved: false, viewport: { width: 390, height: 600 }, scheme: "light", before: null, ...more });
export const ASK = { id: 9, task: 1, state: "open", revision: 2, question: "Merge pull request #212?", options: ["Send back", "Merge"], recommendation: "Merge", command: { argv: ["gh", "pr", "merge", "212"], runs: ["Merge"] } };
export const TASK = {
  id: 1, key: "ENG-212", step: "approve-pr", state: "asleep", repo: "acme/shop", workflow: "implement", pull_request: PR, pull_requests: [PR], own_pull_request: PR, diff: DIFF, asks: [ASK],
  results: [{ run: 7, step: "implement", outcome: "done", attachments: [shotItem(31, "order page, main", { commit_sha: "9d02b1c0" }), shotItem(32, "order page", { before: 31 }), shotItem(33, "settings page")] }],
};
export const file = (path, more) => ({ path, old_path: null, readable: true, status: "modified", similarity: null, old_mode: "100644", new_mode: "100644", old_blob: `o-${path}`, new_blob: `n-${path}`, added: 0, deleted: 0, binary: false, ...more });
export const FILES = { state: "ready", total: 2, cut: false, files: [file("crates/mailer/src/retry.rs", { status: "added", old_blob: null, added: 24 }), file("crates/mailer/src/lib.rs", { added: 2, deleted: 1 })] };
const RETRY = Array.from({ length: 24 }, (_, i) => ({ kind: "add", old: null, new: i + 1, text: i === 9 ? "    pub const MAX_ATTEMPTS: u8 = 3;" : `    let delay_${i} = Duration::from_secs(${i * 5});` }));
const HUNKS = {
  "crates/mailer/src/retry.rs": [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 24, header: "", lines: RETRY }],
  "crates/mailer/src/lib.rs": [{ old_start: 10, old_lines: 3, new_start: 10, new_lines: 4, header: "pub mod mailer;", lines: [
    { kind: "context", old: 10, new: 10, text: "pub mod queue;" },
    { kind: "delete", old: 11, new: null, text: "pub mod send;" },
    { kind: "add", old: null, new: 11, text: "pub mod retry;" },
    { kind: "add", old: null, new: 12, text: "pub mod send;" },
    { kind: "context", old: 12, new: 13, text: "pub mod worker;" },
  ] }],
};
export const hunks = (request) => {
  const path = new URLSearchParams(request.path.split("?")[1]).get("path");
  return { state: "ready", path, cut: false, next: null, binary: false, too_large: false, hunks: HUNKS[path] ?? [] };
};
export const line = (id, path, first, last, body, more) => ({ id, kind: "line", head: HEAD, body, at: ago(5), path, side: "RIGHT", first, last, quote: "x", place: { state: "same", first, last }, ...more });
export const DRAFTS = [
  line(1, "crates/mailer/src/retry.rs", 10, 10, "Read this from config/mailer.toml, as the delays are."),
  line(2, "crates/mailer/src/lib.rs", 11, 12, "Keep send before retry: retry uses it.", { head: "0ld00000", place: { state: "moved", first: 11, last: 12 } }),
  line(3, "crates/mailer/src/lib.rs", 40, 40, "This helper went away; was that meant?", { head: "0ld00000", quote: "fn helper() {}", place: { state: "older", first: null, last: null } }),
  { id: 4, kind: "shot", head: HEAD, body: "Say when the next try is, as a time.", at: ago(3), evidence: 32, x: 0.7, y: 0.45 },
];
export const REVIEW = { state: "ready", repo: "acme/shop", pull_request: 212, head: HEAD, diff_reason: null, login: "sam-acme", drafts: DRAFTS, held: null, sent: [], waits: { ask: 9, revision: 2, question: ASK.question, says: "the comments go with your answer to this ask" }, caps: { drafts: 200, text: 4096, review: 60000 } };
// A picture of an order page, drawn as SVG: the story's screenshots.
const picture = (title, tone) => `<svg xmlns="http://www.w3.org/2000/svg" width="390" height="600" viewBox="0 0 390 600"><rect width="390" height="600" fill="#f7f7f5"/><rect width="390" height="44" fill="#26365e"/><text x="16" y="28" font-family="sans-serif" font-size="17" fill="#fff">Acme Shop</text><text x="16" y="92" font-family="sans-serif" font-size="22" font-weight="700" fill="#111">${title}</text><text x="16" y="250" font-family="sans-serif" font-size="15" fill="#111">Invoice email</text><rect x="250" y="232" width="124" height="26" rx="13" fill="${tone}"/></svg>`;
const image = (svg) => () => new Response(new Blob([svg], { type: "image/svg+xml" }), { status: 200 });
export const routes = (more = {}, id = "1") => ({
  [`GET /api/tasks/${id}`]: TASK,
  [`GET /api/tasks/${id}/files`]: FILES,
  [`GET /api/tasks/${id}/diff`]: hunks,
  [`GET /api/tasks/${id}/description`]: { repo: "acme/shop", number: 212, title: PR.title, url: PR.url, state: "ready", source: "github", body: "Failed invoice emails retry three times.", cut: false, head: HEAD, at: ago(2) },
  "GET /api/tasks/1/review": REVIEW,
  "GET /api/evidence/31": image(picture("Order 2026-1184", "#f6c6c6")),
  "GET /api/evidence/32": image(picture("Order 2026-1184", "#f6dfa0")),
  "GET /api/evidence/33": image(picture("Settings", "#cfe3cf")),
  "POST /api/tasks/1/review/drafts": { ok: "draft 5 kept on acme/shop#212" },
  ...more,
});

export const Following = ({ href, id }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(`${address.location.pathname}${address.location.search}`));
    return () => {
      stop();
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><ReviewPage id={id} /></Framed>;
};

export const sectionOf = (canvas, path) => [...canvas.querySelectorAll(".dfile")].find((one) => one.getAttribute("aria-label") === path);
// The lines that take the focus: a side, or both sides of a wrapped split.
export const codeOf = (section) => section?.querySelector("diffs-container")?.shadowRoot?.querySelector('[role="textbox"]');
export const writes = (server, path, method = "POST") => server.sent.filter((request) => request.method === method && request.path.split("?")[0] === path);
export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
// Picks line 10 of retry.rs, then line 11 with Shift and the arrow, by keyboard alone.
export const pickByKeys = async (canvasElement) => {
  const code = await waitFor(() => {
    const found = codeOf(sectionOf(canvasElement, "crates/mailer/src/retry.rs"));
    expect(found).toBeTruthy();
    return found;
  }, { timeout: 8000 });
  code.focus();
  // Each press waits for the line it moved to, as a person reads the line before the next.
  for (let at = 1; at <= 10; at += 1) {
    await userEvent.keyboard("{ArrowDown}");
    await waitFor(() => expect(address.location.search).toContain(`line=${at}`));
  }
  await userEvent.keyboard("{Shift>}{ArrowDown}{/Shift}");
  await waitFor(() => expect(address.location.search).toContain("line=11"));
};

// The panel's tab and width a wide screen keeps, which each review story starts from.
export const keepTab = (tab) => localStorage.setItem("priory.review.tab", tab);
export const forget = () => {
  localStorage.removeItem("priory.review.tab");
  localStorage.removeItem("priory.review.panel");
  localStorage.removeItem("priory.review.acme/shop#212");
  localStorage.removeItem("priory.review.writing.acme/shop#212");
  for (const key of Object.keys(localStorage)) if (/^priory\.review\.(summary|answer|carried)\./.test(key)) localStorage.removeItem(key);
};
