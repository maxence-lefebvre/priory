import { Mark, PARTY_MARK } from "./Mark.jsx";
import { GroupHeader, Key, TurnSentence } from "./Turn.jsx";

const Row = ({ party, mark, title, taskKey, step, why }) => (
  <div style={{ display: "grid", gridTemplateColumns: "16px minmax(0, 1fr)", columnGap: 12, padding: "12px 16px", borderTop: "1px solid var(--line)" }}>
    <span style={{ paddingTop: 3 }}><Mark kind={mark ?? PARTY_MARK[party]} /></span>
    <div style={{ display: "grid", gap: 2 }}>
      <b style={{ font: "600 var(--type-body) var(--font-ui)", overflowWrap: "anywhere" }}>{title}</b>
      <span style={{ display: "flex", flexWrap: "wrap", columnGap: 10, font: "var(--type-caption) var(--font-ui)", color: "var(--text-3)" }}><Key value={taskKey} /><span>{step}</span></span>
      <TurnSentence party={party} why={why} />
    </div>
  </div>
);

export default {
  title: "Turn/Parts",
  render: (args) => <div style={{ maxWidth: 720, background: "var(--surface)" }}><Row {...args} /></div>,
};

/** The person's turn, with a key whose team is quiet. */
export const Yours = { args: { party: "you", title: "Which staging cluster should the search tests use?", taskKey: "linear:ENG-224", step: "implement", why: "which staging cluster should the tests use?" } };

/** An agent's turn: the arc turns, and stands still under reduced motion. */
export const AgentWorks = { args: { party: "agent", title: "Export invoices as PDF", taskKey: "ENG-240", step: "implement", why: "implement, run 103, 3 min" } };

/** Room and the world, both quiet grey, told apart by shape. */
export const WaitsForRoom = { args: { party: "room", title: "Mutation cleanup, due 01:00", taskKey: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", step: "band later", why: "short of 4 GB of memory" } };
export const WaitsOnTheWorld = { args: { party: "world", title: "Paginate the search results page", taskKey: "github:acme/shop#212", step: "review", why: "waits on CI: 4 of 6 checks" } };

/** What stopped is crimson; it is still the person's turn. */
export const Stopped = { args: { party: "you", mark: "stopped", title: "Retry the invoice mailer", taskKey: "ENG-262", step: "deploy", why: "failed at deploy: exit 1" } };
export const Done = { args: { party: "nobody", title: "Merge the VAT row", taskKey: "ENG-219", step: "merge", why: "pull request #212 merged" } };

/** A long title and a long key wrap whole parts, never mid-word in the key's name. */
export const Long = { args: { party: "world", title: "Move the nightly search index rebuild off the shared runner so the morning report no longer waits for it to finish before it can start", taskKey: "schedule:nightly-search-index-rebuild-for-every-shop-region@2026-12-25T01:00:00Z", step: "a-step-with-a-very-long-name", why: "waits on a review from the person who owns the search index, requested 3 days ago, with no answer yet" } };

/** Group headers over an empty list, a count and a note. */
export const Groups = {
  render: () => (
    <div style={{ maxWidth: 720, background: "var(--bg)" }}>
      <GroupHeader title="Yours" count={0} />
      <p style={{ margin: 0, padding: "0 16px 12px", color: "var(--text-3)", font: "var(--type-caption) var(--font-ui)" }}>Nothing waits on you.</p>
      <GroupHeader title="With agents" count="3, one quiet" />
      <Row party="agent" title="Export invoices as PDF" taskKey="ENG-240" step="implement" why="test pdf::vat_row, 8 min" />
      <GroupHeader title="Waiting for room" count="4, drag to reorder" />
      <GroupHeader title="Done" />
    </div>
  ),
};
