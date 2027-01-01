// The words of a review's end that outlive it: the summary, kept per review and pull request, and
// the written answer, kept per review and ask with the revision it was written for, so a revised
// question keeps the words and the end says so. They outlive a visit to the diff, an Undo and an
// ask that arrives, until the review that carried them applies, or for a pull request no task
// holds, until GitHub has it: GitHub can refuse it, or a push stop it, after the hold.
import { useCallback, useEffect, useState } from "react";

const summaryKey = (review, pull) => `priory.review.summary.${review}.${pull}`;
const answerKey = (review, ask) => `priory.review.answer.${review}.${ask}`;
// What the last send carried, kept beside the summary: a send that applies while the page is away
// still clears its words when the page comes back.
const carriedKey = (review, pull) => `priory.review.carried.${review}.${pull}`;
const NO_END = { summary: null, answer: null, revision: null };

/** A value this device keeps, or null; one that does not parse is dropped. */
export const readKept = (key) => {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null");
  } catch {
    localStorage.removeItem(key);
    return null;
  }
};
/** Keeps `value` on this device under `key`, or drops the key for null. */
export const keep = (key, value) => (value == null ? localStorage.removeItem(key) : localStorage.setItem(key, JSON.stringify(value)));

/**
 * The end's words for review `id`, a task's or a pull request's, on pull request `pull`
 * (`repo#number`), with `ask` the open ask and `sent` the reviews sent. `keys` are the stored keys,
 * which another tab may change: `readEnding` reads them again.
 */
export function useReviewEnding(id, pull, ask, sent, { toGitHub = false } = {}) {
  const keyOfSummary = pull ? summaryKey(id, pull) : null;
  const keyOfAnswer = ask ? answerKey(id, ask.id) : null;
  const keyOfCarried = pull ? carriedKey(id, pull) : null;
  const [ending, setEndingNow] = useState(NO_END);
  const [carried, setCarriedNow] = useState(null);
  const readEnding = useCallback(() => {
    const answer = keyOfAnswer ? readKept(keyOfAnswer) : null;
    // oxlint-disable-next-line react/set-state-in-effect -- the words come from this device's storage, which a new key or another tab changes
    setEndingNow({ summary: keyOfSummary ? readKept(keyOfSummary) : null, answer: answer?.text ?? null, revision: answer?.revision ?? null });
    setCarriedNow(keyOfCarried ? readKept(keyOfCarried) : null);
  }, [keyOfSummary, keyOfAnswer, keyOfCarried]);
  useEffect(readEnding, [readEnding]);
  const setCarried = useCallback((value) => {
    if (keyOfCarried) keep(keyOfCarried, value);
    setCarriedNow(value);
  }, [keyOfCarried]);
  const revisionNow = ask?.revision ?? null;
  const setEnding = useCallback((next) => {
    setEndingNow((now) => {
      const value = typeof next === "function" ? next(now) : next;
      // An answer keeps the revision it was first written for.
      const revision = value.answer == null ? null : value.revision ?? now.revision ?? revisionNow;
      if (keyOfSummary) keep(keyOfSummary, value.summary);
      if (keyOfAnswer) keep(keyOfAnswer, value.answer == null ? null : { text: value.answer, revision });
      return { ...value, revision };
    });
  }, [keyOfSummary, keyOfAnswer, revisionNow]);
  // What the last send carried. Once it applies, a field clears only while it still holds those
  // words: an answer the send left out, an answer to another ask, or words added during the hold, stay.
  const applied = carried != null && (sent ?? []).some((one) => one.call === carried.call && one.outcome === "applied" && (!toGitHub || one.github?.state === "posted"));
  const askId = ask?.id;
  useEffect(() => {
    if (!applied) return;
    // oxlint-disable-next-line react/set-state-in-effect -- the storage clears with the state, once the server says the review applied
    setEnding((now) => ({
      ...now,
      summary: carried.summary != null && now.summary === carried.summary ? null : now.summary,
      answer: carried.answer != null && carried.ask === askId && now.answer === carried.answer ? null : now.answer,
    }));
    setCarried(null);
  }, [applied, carried, setEnding, setCarried, askId]);
  return { ending, setEnding, setCarried, readEnding, keys: [keyOfSummary, keyOfAnswer, keyOfCarried] };
}
