import { LinkCards } from "./LinkCards.jsx";

const link = (title, url, kind) => ({ title, url, kind });

export default {
  title: "LinkCards",
  component: LinkCards,
  render: (args) => <div style={{ padding: 24, maxWidth: 960 }}><LinkCards {...args} /></div>,
};

/** One card per kind. The label and host always show. */
export const Kinds = {
  args: {
    links: [
      link("Review, screenshots and charts", "https://claude.ai/artifact/example", "artifact"),
      link("A title that says Claude artifact but points elsewhere", "https://files.example.net/artifact/x", "page"),
      link("p95 latency before and after", "https://metrics.example.com/p95.png", "image"),
      link("Rate limit notes", "https://docs.example.com/rate-limit", "doc"),
      link("A long title wraps onto a second line inside the card and never past its edge, on a phone too", "https://github.com/example/repo/pull/1", "page"),
    ],
  },
};

/** On the ask detail, two links or more take a heading. */
export const OnAnAsk = { args: { heading: "Open these before you answer", links: Kinds.args.links.slice(0, 2) } };

/** Links a post on the log dropped are only on the task's runner. */
export const Dropped = { args: { links: Kinds.args.links.slice(0, 1), more: 2, runner: "laptop" } };

/** A link stored by an older build that fails the check shows its title as text. */
export const Unsafe = { args: { links: [link("Open the dashboard", "javascript:alert(1)")] } };
