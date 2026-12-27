import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { history as address } from "../router.js";
import { DeskDrawer, DeskList, DeskPage } from "./Desk.jsx";
import { seedFlows } from "../.storybook/factory.js";

// A queue jam of ten holders, which waits on the room, beside a turn of every kind that can be an
// alarm, each with its longest real words. The jam stays out of the deck, and each alarm's whole title
// in the reader, 120 characters at most, takes no more than five lines on a phone or three on a wide
// screen, so the dock stays in view.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const you = (why) => ({ party: "you", why });
const GB = 2 ** 30;
const HOLDERS = [
  { holds: "grant", name: "ENG-21", key: "linear:ENG-21", title: "Fix the login", bytes: 10 * GB, memory: "10.0 GB", since: ago(64), is: null, marked: false },
  { holds: "runs", count: 7, bytes: 7 * GB / 2, memory: "3.5 GB" },
  { holds: "run", name: "ENG-20", key: "linear:ENG-20", title: "Split the parser", bytes: 2 * GB, memory: "2.0 GB", since: ago(86), is: null, marked: false },
  { holds: "grant", name: "a person", key: null, title: null, bytes: GB, memory: "1.0 GB", since: ago(16), is: null, marked: false },
];
const JAM_TITLE = "The queue on desktop is full: ENG-12 has waited 51 min for 4.2 GB";
const JAM = {
  kind: "jam", id: 3, task: 0, key: null, step: null, lane: null, since: ago(51), priority: "alarm", runner: "desktop",
  title: JAM_TITLE, what: `${JAM_TITLE}; held by ENG-21 Fix the login: a 10.0 GB grant since 08:12, 7 runs promise 3.5 GB, ENG-20 Split the parser: a run that promises 2.0 GB since 07:50, a person: a 1.0 GB grant since 09:00`, next: "It starts when a run or a grant ends.",
  head: { name: "ENG-12", key: "linear:ENG-12", title: "Speed up the build" }, holders: HOLDERS, turn: { party: "room", why: JAM_TITLE },
};

// A task's title is cut at 120 characters, the longest a stopped task's card can show.
const LONG = "Move the invoice export to the background queue so that a large account's PDF never times out the request it was asked";
const alarm = (fields) => ({ priority: "alarm", since: ago(40), step: fields.task && fields.kind !== "stall" ? "implement" : null, lane: null, turn: you("work stopped"), ...fields });
const ALARMS = [
  alarm({ kind: "blocked", id: 7, task: 7, key: "ENG-227", what: "The default cluster refused the connection twice" }),
  alarm({ kind: "failed", id: 8, task: 8, key: "ENG-228", what: "The build ran out of memory at 6.0 GB" }),
  alarm({ kind: "prompt", id: 9, task: 9, key: "ENG-229", what: "The agent may not have read its prompt" }),
  alarm({ kind: "command", id: 10, task: 10, key: "ENG-230", what: "The deploy may have run: its pane closed before it exited" }),
  alarm({ kind: "delivery", id: "ask-4", task: null, key: null, title: "an answer did not reach its session", what: "the deliver command exited 1 after 3 tries: the session's terminal is gone" }),
  alarm({ kind: "base", id: 11, task: null, key: null, title: "a base branch is red", what: "acme/shop main is red: 4 pull requests wait at their merge gate" }),
  alarm({ kind: "report", id: 12, task: null, key: null, title: "the intake fails to poll github", what: "intake: github: GET /repos/acme/shop/issues answered 502 Bad Gateway three times since 09:12; the next poll is at 09:30" }),
  alarm({ kind: "report", id: 13, task: null, key: null, title: "a merge landed wrong", what: "priory: landed wrong: acme/shop#212 merged with a red check, ci/test, at 4c1f9e2" }),
  alarm({ kind: "stall", id: 14, task: 4, key: "ENG-12", title: "the queue is stalled: short of memory", what: "short of memory by 4.2 GB; task 4 waits for room" }),
];
const deskOf = (turns) => ({ revision: 4, counts: { asleep: 0 }, items: [...turns, JAM], ranked: [...turns, JAM], next: null });
const TASKS = [7, 8, 9, 10].map((id) => ({ id, key: `ENG-${220 + id}`, state: id === 8 ? "failed" : "blocked", repo: "acme/shop", title: LONG, reason: "work stopped" }));

const seedOf = (turns) => (cache) => {
  seedFlows(cache);
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), deskOf(turns));
  cache.setQueryData(keyOf("asks"), { asks: [], bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), { running: [], waiting: [], asleep: [], up_next: [] });
  cache.setQueryData(keyOf("tasks"), { tasks: TASKS, older: 0 });
  cache.setQueryData(history(null).queryKey, { pages: [{ since: Date.now() - 3600_000, items: [], failures: [], more: false, next: null, revision: 1 }], pageParams: [null] });
};

const Deck = () => (useSize() === "compact" ? <DeskPage /> : <><DeskList /><DeskDrawer /></>);

// The Desk at the address `href`, which the router follows, as the app draws it.
const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(`${location.pathname}${new URL(href, "http://here").search}`);
    const stop = address.subscribe(() => setAt(`/${address.location.search}`));
    return () => {
      stop();
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><Deck /></Framed>;
};

// Each alarm's card in turn: the story's own button opens the next one.
const CARDS = ALARMS.map((item) => `/?card=${encodeURIComponent(`${item.kind}:${item.id}`)}`);
const Cards = () => {
  const [at, setAt] = useState(0);
  return <><button type="button" className="sr" onClick={() => setAt(at + 1)}>Open the next alarm</button><Following key={at} href={CARDS[at]} /></>;
};

export default {
  title: "Desk/Jam",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/?list=all" },
  parameters: { layout: "fullscreen", seed: seedOf([ALARMS[0], ALARMS[4]]) },
};

/** All on a phone: the jam waits on others, with its holders, and counts in no turn. */
export const OnAPhone = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByText(JAM_TITLE);
    await expect(page.getByRole("heading", { level: 1 })).toHaveTextContent("Your turn2");
    await expect(page.getByRole("list", { name: "What holds the room" }).children).toHaveLength(HOLDERS.length);
  },
};

/** The list beside the card at 1440 px. */
export const Wide = { globals: { viewport: { value: "desktop" } }, args: { href: "/?card=blocked%3A7" } };

// Each alarm's whole title, in the reader, in no more lines than `most`.
const fits = (most) => async ({ canvasElement, step }) => {
  const page = within(canvasElement);
  for (const [at, item] of ALARMS.entries()) {
    await step(`${item.kind} ${item.id}: its title takes at most ${most} lines`, async () => {
      if (at) await userEvent.click(page.getByRole("button", { name: "Open the next alarm" }));
      await waitFor(() => expect(canvasElement.querySelector(".rbar .pos")).toHaveTextContent(`${at + 1} of ${ALARMS.length}`));
      const title = canvasElement.querySelector("#card-q");
      const lines = Math.round(title.getBoundingClientRect().height / parseFloat(getComputedStyle(title).lineHeight));
      await expect(lines).toBeLessThanOrEqual(most);
    });
  }
};

/** Every alarm's reader on a phone: five lines at most. */
export const AlarmTitlesOnAPhone = { render: () => <Cards />, globals: { viewport: { value: "phone" } }, parameters: { seed: seedOf(ALARMS) }, play: fits(5) };

/** Every alarm's reader at 1440 px: three lines at most. */
export const AlarmTitlesWide = { render: () => <Cards />, globals: { viewport: { value: "desktop" } }, parameters: { seed: seedOf(ALARMS) }, play: fits(3) };
