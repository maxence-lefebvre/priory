// The review guide on the page: its read, the start as the review opens, the writes, the steps placed
// on the diff on screen, what the guide leaves out, and the walk this device keeps.
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { keepProgress, namesOf, outsideOf, progressOf, scoreOf, startsOnOpen, stateOf, stationsOf, stepsOf } from "../guide.js";
import { guide as guideRead } from "../reads/guide.js";
import { guideOnOpen } from "../review.js";
import { failureWords, post, writeRefusal } from "../session.js";
import { leftOut, rangeOf } from "../steps.js";
import { useGuide, useMoves, useStepHunks } from "./useReview.js";

const EMPTY = [];
const BLANK = { visited: EMPTY, at: null, first: {} };
const lineKeys = (side, range) => {
  const keys = new Set();
  if (range) for (let line = range.start; line <= range.end; line += 1) keys.add(`${side}:${line}`);
  return keys;
};

/** Whether the browser says it is online, kept as it changes. */
function useOnline() {
  const [online, setOnline] = useState(() => navigator.onLine !== false);
  useEffect(() => {
    const on = () => setOnline(true);
    const off = () => setOnline(false);
    addEventListener("online", on);
    addEventListener("offline", off);
    return () => {
      removeEventListener("online", on);
      removeEventListener("offline", off);
    };
  }, []);
  return online;
}

/**
 * The guide of task `task` while the review shows commits `at`, with `files` and `lines` changed
 * lines, for pull request `pull`. `wanted` says the page has a diff and a pull request to guide.
 */
export function useWalk(task, { at, files, lines, pull, wanted }) {
  const cache = useQueryClient();
  const online = useOnline();
  const query = useGuide(task, wanted);
  const read = query.data;
  const state = stateOf(read);
  const ready = read?.state === "ready" && read.guide ? read : null;
  const [sending, setSending] = useState(null);

  const settle = useCallback(async (body) => {
    const { queryKey } = guideRead(task);
    // A read that left before this write must not land after it and show the state before it.
    await cache.cancelQueries({ queryKey });
    if (body) cache.setQueryData(queryKey, body);
    cache.invalidateQueries({ queryKey });
  }, [cache, task]);
  const write = useCallback(async (kind, path, body, refused) => {
    setSending({ kind, error: null });
    try {
      const reply = await post(path, body);
      // Another start reads the diff: this one waits for that guide, read again until it shows.
      if (reply.status === 202 && kind === "start") {
        await settle(null);
        return setSending({ kind, error: null, starting: Date.now() });
      }
      if (reply.status === 200 && kind === "start") await settle(reply.body);
      else if (reply.status < 300) await settle(null);
      if (reply.status < 300) return setSending(null);
      return setSending({ kind, error: reply.status === 409 ? `${refused}: ${reply.body.reason ?? reply.body.error ?? "the server refused it"}.` : writeRefusal(reply.status, reply.body) });
    } catch (error) {
      return setSending({ kind, error: `${refused}: ${failureWords(error)}. Try again.` });
    }
  }, [settle]);
  const start = useCallback(() => write("start", `/api/tasks/${task}/guide`, {}, "No guide started"), [write, task]);
  const stop = useCallback((id) => write("stop", `/api/tasks/${task}/guide/stop`, { guide: id }, "Not stopped"), [write, task]);

  // After a 202, the read comes again every 2 s while the guide reads "No guide yet", for 30 s at most.
  const starting = sending?.starting && (state === "idle" || state === "loading") ? sending.starting : null;
  const refetch = query.refetch;
  useEffect(() => {
    if (!starting) return undefined;
    const timer = setTimeout(() => {
      if (Date.now() - starting > 30_000) setSending({ kind: "start", error: "No guide started: the other start did not finish. Try again." });
      else refetch();
    }, 2000);
    return () => clearTimeout(timer);
  }, [starting, read, refetch]);
  // A start that waited on another ends once the read shows its guide.
  const shownSending = sending?.starting && !starting ? null : sending;

  // The start as the review opens: decided once, on the first read since the page opened, so a
  // reload, a refresh or a push never starts a second guide.
  const decided = useRef(false);
  const merged = pull?.state === "merged" || pull?.state === "closed";
  const auto = guideOnOpen();
  useEffect(() => {
    if (decided.current || !query.isFetchedAfterMount || !read || !files) return;
    decided.current = true;
    // The start sets the panel's state, which this effect must not do as it runs.
    if (startsOnOpen({ read, lines, auto, merged })) Promise.resolve().then(start);
  }, [query.isFetchedAfterMount, read, files, lines, auto, merged, start]);

  const named = useMemo(() => namesOf(files ?? EMPTY), [files]);
  const written = useMemo(() => stepsOf(ready?.guide, named), [ready, named]);
  const questions = ready?.guide?.quiz?.questions ?? EMPTY;
  // The guide's lines sit at its own commit. When the screen shows another, each step moves through
  // the push between them; when the screen shows the guide's commit after a push, the same read
  // says which steps the push changed.
  const from = ready?.head ?? null;
  const shown = at?.head ?? null;
  const translate = Boolean(from && shown && from !== shown);
  // A guide written for a push the screen does not show yet: its lines move back to the diff on
  // screen, and no line there is new since the guide.
  const behind = translate && !ready?.stale;
  const to = translate ? shown : ready?.stale ? ready.current_head : from;
  const cites = useMemo(() => questions.map((question) => /^(.*):([\d-]+)$/.exec(String(question.cite ?? ""))).map((found) => (found ? { name: found[1], range: rangeOf(found[2]) } : null)), [questions]);
  const names = useMemo(() => [...new Set([...written.flatMap((step) => [step.name, ...step.more.map((one) => one.name)]), ...cites.filter(Boolean).map((cite) => cite.name)])], [written, cites]);
  const moves = useMoves(task, from, to, names);
  const place = useCallback((name, range, side) => {
    const placed = moves.at(name, range);
    return {
      file: named.get(translate ? placed?.path : name) ?? null,
      range: translate ? (placed && range ? { start: placed.start, end: placed.end } : null) : range,
      side,
      reading: placed === undefined,
      unplaced: placed === null,
      changed: Boolean((ready?.stale || translate) && placed?.changed),
      fresh: translate && !behind ? placed?.fresh ?? EMPTY : EMPTY,
    };
  }, [moves, translate, behind, named, ready?.stale]);
  const steps = useMemo(() => written.map((step) => {
    const side = step.file?.status === "deleted" ? "old" : "new";
    const at = place(step.name, step.range, side);
    const marks = { step: lineKeys(side, at.range), fresh: new Set(at.fresh.map((line) => `new:${line}`)), cite: new Set() };
    return { ...step, ...at, file: at.file ?? step.file, marks, more: step.more.map((one) => ({ ...one, ...place(one.name, one.range, side) })) };
  }), [written, place]);
  const cited = useMemo(() => cites.map((cite) => (cite ? { ...cite, ...place(cite.name, cite.range, "new") } : null)), [cites, place]);
  // The changed lines of the steps' own files that no step shows, each file's `{ file, count, first }`,
  // or null while they are read: a step can show 5 lines of a file that changes 900.
  const stepFiles = useMemo(() => [...new Set(steps.flatMap((step) => [step.file, ...step.more.map((one) => one.file)]).filter(Boolean))], [steps]);
  const stepPaths = useMemo(() => stepFiles.map((file) => file.path), [stepFiles]);
  const hunksRead = useStepHunks(task, at, stepPaths, Boolean(ready));
  const left = useMemo(() => {
    if (!ready) return EMPTY;
    if (!hunksRead.data || steps.some((step) => step.reading)) return null;
    return stepFiles.map((file) => {
      const ranges = steps.flatMap((step) => [...(step.file === file ? [step.range] : []), ...step.more.filter((one) => one.file === file).map((one) => one.range)]);
      const side = file.status === "deleted" ? "old" : "new";
      const read = hunksRead.data.files.find((one) => one.path === file.path);
      const out = leftOut(read?.hunks ?? EMPTY, ranges, side);
      // Lines past the first page are in no step unless a step holds the whole file.
      const past = ranges.some((range) => !range) ? 0 : Math.max((file.added ?? 0) + (file.deleted ?? 0) - out.read, 0);
      return { file, count: out.count + past, first: out.first, side };
    }).filter((one) => one.count > 0);
  }, [ready, hunksRead.data, steps, stepFiles]);
  const outside = useMemo(() => (ready ? { ...outsideOf(ready, files ?? EMPTY, named, steps), lines: left } : { files: EMPTY, names: EMPTY, lines: EMPTY }), [ready, files, named, steps, left]);
  const stations = useMemo(() => stationsOf(steps, outside.files.length + outside.names.length + (outside.lines?.length ?? 0), questions.length), [steps, outside, questions.length]);
  // Each file's steps: a file a step names only in its `more` carries that step's number too.
  const byFile = useMemo(() => {
    const found = new Map();
    for (const step of steps) {
      for (const file of new Set([step.file, ...step.more.map((one) => one.file)])) if (file) found.set(file, [...(found.get(file) ?? []), step.n]);
    }
    return found;
  }, [steps]);

  // The walk this device keeps for the guide: the stations visited, the last one, first tries.
  const id = ready?.id ?? null;
  const keyed = id ? `${id}:${ready.head}` : null;
  // A new guide, or a push's, starts a walk of its own: what is held belongs to one guide.
  const loaded = useMemo(() => (keyed ? progressOf(localStorage, keyed) : BLANK), [keyed]);
  const [held, setHeld] = useState({ keyed: null, progress: BLANK, station: null });
  const own = held.keyed === keyed;
  const progress = own ? held.progress : loaded;
  const station = own ? held.station : null;
  const change = useCallback((next, at = station) => {
    setHeld({ keyed, progress: next, station: at });
    if (keyed) keepProgress(localStorage, keyed, next);
  }, [keyed, station]);
  const go = useCallback((next) => {
    if (!next || !keyed) return setHeld({ keyed, progress, station: next ?? null });
    return change({ ...progress, visited: progress.visited.includes(next) ? progress.visited : [...progress.visited, next], at: next }, next);
  }, [change, keyed, progress]);
  const by = useCallback((step) => {
    const at = stations.indexOf(station);
    const next = stations[Math.min(Math.max(at + step, 0), stations.length - 1)];
    if (at < 0 && step < 0) return;
    go(next ?? null);
  }, [stations, station, go]);
  const answer = useCallback(async (question, option) => {
    const reply = await post(`/api/tasks/${task}/guide/answers`, { guide: id, question, option });
    if (reply.status !== 200) throw new Error(reply.status === 409 ? reply.body.error ?? "the server refused it" : writeRefusal(reply.status, reply.body));
    if (!(question in progress.first)) change({ ...progress, first: { ...progress.first, [question]: reply.body.right } });
    settle(null);
    return reply.body;
  }, [task, id, progress, change, settle]);
  const retake = useCallback(() => change({ ...progress, first: {} }), [change, progress]);
  const score = useMemo(() => scoreOf(ready?.guide?.quiz, ready?.answers, progress.first), [ready, progress.first]);

  return {
    read, state, ready, error: query.isError ? query.error : null, refetch: query.refetch, online, sending: shownSending, start, stop, auto, merged,
    steps, cited, outside, stations, station, go, by, byFile, visited: progress.visited, last: progress.at, translate, behind, moves: moves.state,
    questions, answer, retake, score, firstTries: progress.first,
  };
}
