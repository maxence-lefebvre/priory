// The Desk's folds (docs/design/desk-alerts.md, slices 18 to 20): asks at one human step as one
// group row, what a cause holds under one row, what the lead can take, and what was answered for the
// person while away. No drawing, no IO.
import { windowWord } from "./usage.js";
import { cardKey } from "./desk.js";

const upper = (/** @type {string} */ text) => `${text[0]?.toUpperCase() ?? ""}${text.slice(1)}`;

/**
 * The desk's aggregates as group rows, by the key of each member: `group:<workflow>/<step>`, its
 * title, its members' keys oldest first, and the warning priority its asks have.
 * @param {any} desk `/api/desk`
 */
export function groupsOf(desk) {
  /** @type {Map<string, any>} */
  const byMember = new Map();
  for (const aggregate of desk?.aggregates ?? []) {
    const group = { kind: "group", id: `${aggregate.workflow}/${aggregate.step}`, priority: aggregate.priority ?? "warning", title: aggregate.title, step: aggregate.step, since: aggregate.since, members: aggregate.members.map((/** @type {any} */ id) => `ask:${id}`), questions: aggregate.questions ?? [] };
    for (const member of group.members) byMember.set(member, group);
  }
  return byMember;
}

/**
 * A band's rows as the list draws them: each group of two or more members it shows in place of its
 * first member, then, when `unfolded` holds the group's key, its members inside it. A member whose
 * group lost the others in this band stands alone.
 * @param {any[]} items @param {Map<string, any>} groups @param {Set<string>} unfolded
 * @returns {{ item: any, inside: boolean }[]}
 */
export function rowsOf(items, groups, unfolded) {
  const here = (/** @type {any} */ group) => items.filter((item) => group.members.includes(cardKey(item)));
  const drawn = new Set();
  return items.flatMap((item) => {
    const group = groups.get(cardKey(item));
    const members = group ? here(group) : [];
    if (members.length < 2) return [{ item, inside: false }];
    if (drawn.has(group.id)) return [];
    drawn.add(group.id);
    const row = { ...group, members: members.map(cardKey), since: members[0].since };
    return [{ item: row, inside: false }, ...(unfolded.has(cardKey(row)) ? members.map((member) => ({ item: member, inside: true })) : [])];
  });
}

/** What clears a spend or usage cap, by its id. @param {string} cap */
function capClears(cap) {
  if (cap.startsWith("usage.")) return "It clears with a higher ceiling (`priory budget set`), a lower reading, or the end of its window.";
  const span = cap.endsWith(".week") ? "week" : "day";
  return `It clears when the next ${span} begins, or once the cap is raised in the factory's files.`;
}

/**
 * The causes that hold work (docs/daemon/desk.md, Returned from a fold): the pause, each spend or
 * usage cap and the log's cut, each with what it folds and what clears it, then each cause that
 * cleared in the last 24 hours with what came back. A cause is no turn: its key is `cause:<id>`, with
 * the ids of the desk's `returned`.
 * @param {any} desk `/api/desk` @param {(iso: string) => string} clock
 */
export function causesOf(desk, clock) {
  // The daemon's line in the page's clock: "paused since 2026-12-29T23:33:39Z" reads "Paused since 00:33".
  const spoken = (line) => upper(String(line ?? "").replace(/\d{4}-\d\d-\d\dT\d\d:\d\d(?::\d\d(?:\.\d+)?)?Z/g, (iso) => clock(iso)).replace(/([^.])$/, "$1."));
  const held = [];
  const pause = desk?.pause;
  if (pause) {
    const reason = /^paused since \S+(?: until \S+)?(?:: (.*))?$/.exec(pause.line ?? "")?.[1] ?? null;
    held.push({ id: "pause", icon: "pause", title: `Paused${pause.until ? ` until ${clock(pause.until)}` : ""}${reason ? `: ${reason}` : ""}`, line: spoken(pause.line), since: /^paused since (\S+)/.exec(pause.line ?? "")?.[1] ?? null, folded: pause.folded ?? [],
      clears: pause.until ? `The pause ends at ${clock(pause.until)}.` : "It clears with `priory unpause`." });
  }
  for (const cap of desk?.spend_caps ?? []) {
    // A usage cap's reading, ceiling and reset are the plan usage meters' to say, once.
    const usage = cap.cap.startsWith("usage.") ? windowWord(cap.cap.slice(6)) : null;
    held.push({ id: `cap:${cap.cap}`, icon: usage ? "gauge" : "hourglass", title: usage ? `New runs wait at the ${usage} cap` : upper(String(cap.line).split(";")[0]),
      line: usage ? `Plan usage shows the ${usage} window's reading, its cap, its pace and when it resets.` : spoken(cap.line), usage: Boolean(usage), since: null, folded: cap.folded ?? [], clears: capClears(cap.cap) });
  }
  if (desk?.log) held.push({ id: "log", icon: "unplug", title: "This runner cannot reach its log", line: spoken(desk.log.line), since: desk.log.since ?? null, folded: desk.log.folded ?? [], clears: "It clears once the log answers again." });
  const holding = held.map((cause) => ({ ...cause, kind: "cause", priority: "caution", cleared: null }));
  const cleared = (desk?.returned ?? []).filter((entry) => !holding.some((cause) => cause.id === entry.cause)).map((entry) => ({
    kind: "cause", id: entry.cause, priority: "caution", icon: "rotate-ccw", title: entry.cause.startsWith("cap:usage.") ? `Cleared: the ${windowWord(entry.cause.slice(10))} cap` : `Cleared: ${spoken(String(entry.line).split(";")[0]).replace(/\.$/, "")}`, line: spoken(entry.line), since: entry.at, folded: [], clears: null, cleared: { at: entry.at, items: entry.items ?? [] },
  }));
  return [...holding, ...cleared];
}

/** What a cause row says under its title: how much it holds, or what came back. @param {any} cause */
export function causeLine(cause) {
  if (cause.cleared) return cause.cleared.items.length === 1 ? "1 came back to the desk" : `${cause.cleared.items.length} came back to the desk`;
  const count = cause.folded.length;
  return count === 1 ? "1 task waits under it" : `${count} tasks wait under it`;
}

/**
 * What the lead can take of the person's turns (docs/daemon/tools.md, Hand an ask to the lead): the
 * asks of this runner whose lead takes them now, and those that stay, each with the daemon's reason.
 * @param {any[]} deck the person's turns
 */
export function leadOf(deck) {
  const asks = deck.filter((item) => item.kind === "ask");
  const takes = asks.filter((item) => item.lead && !item.lead_refusal && !item.routed_to && !item.pending_handover);
  const leads = [...new Set(takes.map((item) => item.lead))];
  const stays = asks.filter((item) => !takes.includes(item)).map((item) => ({ item, why: item.lead_refusal ?? (item.pending_handover ? "a hand-over of it is held" : "its task's trigger names no lead") }));
  return { takes, stays, lead: leads.length === 1 ? leads[0] : null };
}

/**
 * What a bulk hand-over did, in words (`POST /api/handovers`): what went, what the daemon refused and
 * why, what it may still apply, and what was not sent. `titleOf` names an ask by its id.
 * @param {{ handed: any[], refused: any[], unknown: any[], unsent: any[] }} reply
 * @param {(id: any) => string} titleOf @param {string} lead
 */
export function handedWords(reply, titleOf, lead) {
  const asked = reply.handed.length + reply.refused.length + reply.unknown.length + reply.unsent.length;
  const quote = (/** @type {any} */ id) => `“${titleOf(id)}”`;
  const parts = [reply.handed.length === asked ? `Handed ${asked} to ${lead}.` : `Handed ${reply.handed.length} of ${asked} to ${lead}.`];
  if (reply.refused.length) parts.push(`Not handed: ${reply.refused.map((each) => `${quote(each.id)}, ${String(each.error).replace(/\.$/, "")}`).join("; ")}.`);
  if (reply.unknown.length) parts.push(`May still apply: ${reply.unknown.map((each) => quote(each.id)).join(", ")}. Check the desk before you send again.`);
  if (reply.unsent.length) parts.push(`Not sent, since the daemon did not answer: ${reply.unsent.map(quote).join(", ")}.`);
  return parts.join(" ");
}

const FOR_YOU = ["autopilot", "auto", "lead"];

/**
 * What happened for the person while away, from History's first page since their line: the asks
 * answered for them, by autopilot, an auto level or a lead, the merges and the failures. Null when
 * nothing of it happened.
 * @param {any} page `/api/history`'s first page
 */
export function awayOf(page) {
  if (!page) return null;
  const answered = page.items.filter((/** @type {any} */ item) => FOR_YOU.includes(item.kind));
  const merged = page.items.filter((/** @type {any} */ item) => item.kind === "merge");
  const failed = page.failures ?? [];
  if (!answered.length && !merged.length && !failed.length) return null;
  return { since: new Date(page.since).toISOString(), answered, merged, failed, more: Boolean(page.more) };
}

/** Who answered for the person, as a row names them: Autopilot, Auto answer, or the lead's name. @param {any} item */
export const answeredFor = (item) => (item.kind === "autopilot" ? "Autopilot" : item.kind === "auto" ? "Auto answer" : String(item.by ?? "").replace(/^agent:/, "") || "The lead");

/** Why the open ask stays with the person, when H finds no hand-over to press. @param {any} item */
export const staysWords = (item) => `Stays with you: ${item.lead_refusal ?? "its task's trigger names no lead"}.`;

/**
 * What the list `list` draws, top to bottom: each band it shows with the causes that hold work in it
 * (Limits holds every cause) and its rows, then the turns that came in since the person looked.
 * `order` is the keys a reader steps through: every row drawn, causes and groups included.
 * @param {any} lists `bandsOf` @param {string} list @param {Map<string, any>} groups @param {any[]} causes @param {Set<string>} unfolded
 */
export function drawnOf(lists, list, groups, causes, unfolded) {
  const bands = lists.bands
    .filter((/** @type {any} */ band) => list === "all" || band.key === list)
    .map((/** @type {any} */ band) => ({ ...band, causes: band.key === "limits" ? causes : [], rows: rowsOf(band.items, groups, unfolded) }))
    .filter((/** @type {any} */ band) => list !== "all" || band.items.length || band.causes.length);
  const fresh = rowsOf(list === "all" ? lists.fresh : lists.fresh.filter((/** @type {any} */ item) => lists[list]?.includes(item)), groups, unfolded);
  const order = [...bands.flatMap((/** @type {any} */ band) => [...band.causes, ...band.rows.map((/** @type {any} */ row) => row.item)]), ...fresh.map((row) => row.item)];
  return { bands, fresh, order };
}
