// Link cards (DESIGN.md, Link cards): what a card of a result's, a report's or an ask's link shows.

const KINDS = { artifact: ["panels-top-left", "Artifact"], image: ["image", "Image"], doc: ["file-text", "Doc"], page: ["globe", "Page"] };

/** Whether `url` is a Claude artifact's address: claude.ai, under /artifact/ or /code/artifact/. */
const claudeArtifact = (url) => url.hostname === "claude.ai" && /^\/(code\/)?artifact\//.test(url.pathname);

/**
 * The card of `link`: its title, URL, icon and caption of label and host. A link stored by an
 * older build or a mirror is checked again, and one that is not a plain `https:` URL is `unsafe`.
 * @param {{ title?: string, url?: string, kind?: string }} link
 * @returns {{ title: string, unsafe: true } | { title: string, url: string, icon: string, caption: string }}
 */
export function linkCard(link) {
  const title = String(link?.title ?? "");
  let url = null;
  try {
    url = new URL(String(link?.url ?? ""));
  } catch {
    url = null;
  }
  if (!url || url.protocol !== "https:" || url.username || url.password || !url.hostname) return { title, unsafe: true };
  const claude = claudeArtifact(url);
  // Own keys only: a kind such as "constructor" or "__proto__" names no kind.
  const [icon, label] = KINDS[Object.hasOwn(KINDS, link.kind) ? link.kind : claude ? "artifact" : "page"];
  return { title, url: url.href, icon, caption: `${claude ? "Claude artifact" : label}, ${url.hostname}` };
}

/** "2 more links are only on laptop.", for the links a post on the log dropped. */
export const droppedLinks = (count, runner) => (count > 0 ? `${count} more ${count === 1 ? "link is" : "links are"} only on ${runner}.` : "");

/**
 * The links of a task's results, newest result first, each `{ step, at, links }`, with none for a
 * result without links. A result from an older build carries no `links`.
 */
export const resultLinks = (results) => (results || []).filter((result) => result.links?.length).map((result) => ({ key: `${result.run} ${result.step}`, step: result.step, at: result.created, links: result.links })).reverse();
