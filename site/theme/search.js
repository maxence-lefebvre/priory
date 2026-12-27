"use strict";

// Search results by section. mdBook's searcher.js fills #mdbook-searchresults with one flat list.
// This sorts it into the sections of the bottom bar and labels each group. The group that holds the
// best result comes first; the chips keep the bar's order.
// The arrow keys of searcher.js walk the list's items, so the groups stay items of one list:
// a label is an attribute of a group's first item, and a filter takes the other items out.

/**
 * Sort result addresses into sections.
 * `addresses` are paths from the site's root, such as "concepts/waits.html#holds".
 * `sections` are [name, folder] pairs in the bar's order; the landing page belongs to the first.
 * Returns [{ name, items }] in that order, with `items` the indexes of its results in rank order.
 * A result in no section's folder comes last, under "Other".
 */
function searchGroups(addresses, sections) {
  const groups = sections.map(([name]) => ({ name, items: [] }));
  const other = { name: "Other", items: [] };
  addresses.forEach((address, index) => {
    const path = address.split(/[?#]/)[0];
    const folder = path.includes("/") ? path.slice(0, path.indexOf("/")) : null;
    const at = path === "index.html" || path === "" ? 0 : sections.findIndex(([, f]) => f === folder);
    (at === -1 ? other : groups[at]).items.push(index);
  });
  return other.items.length ? [...groups, other] : groups;
}

/** The groups that hold a result, the one with the best-ranked result first. */
function byBestResult(groups) {
  return groups.filter((g) => g.items.length).sort((a, b) => a.items[0] - b.items[0]);
}

if (typeof module !== "undefined") module.exports = { searchGroups, byBestResult };

(function () {
  if (typeof document === "undefined") return;
  const list = document.getElementById("mdbook-searchresults");
  const chips = document.querySelector("#mdbook-searchresults-outer .chips");
  const sections = [...document.querySelectorAll(".tabbar a[data-folder]")].map((a) => [a.textContent.trim(), a.dataset.folder]);
  if (!list || !chips || !sections.length) return;

  let shown = "All";
  let groups = [];
  let items = [];

  const address = (li) => (li.querySelector("a")?.getAttribute("href") || "").slice(path_to_root.length);

  const render = () => {
    const focused = list.querySelector("li.focus");
    list.replaceChildren();
    byBestResult(groups).forEach((group) => {
      if (shown !== "All" && shown !== group.name) return;
      group.items.forEach((index, n) => {
        const li = items[index];
        if (n === 0) li.dataset.group = `${group.name}, ${group.items.length}`;
        else delete li.dataset.group;
        list.append(li);
      });
    });
    if (focused && !focused.isConnected) focused.classList.remove("focus");
    chips.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.section === shown)));
    // Drop the records of this change, so the observer sees only searcher.js's.
    observer.takeRecords();
  };

  const chip = (name, count) => {
    const button = document.createElement("button");
    button.type = "button";
    button.dataset.section = name;
    button.disabled = count === 0;
    button.innerHTML = `${name} <i>${count}</i>`;
    return button;
  };

  const regroup = () => {
    items = [...list.children];
    if (!items.length) {
      chips.hidden = true;
      return;
    }
    groups = searchGroups(items.map(address), sections);
    if (shown !== "All" && !groups.some((g) => g.name === shown && g.items.length)) shown = "All";
    chips.replaceChildren(chip("All", items.length), ...groups.map((g) => chip(g.name, g.items.length)));
    chips.hidden = false;
    render();
  };

  const observer = new MutationObserver(regroup);
  observer.observe(list, { childList: true });

  chips.addEventListener("click", (e) => {
    const button = e.target.closest("button");
    if (!button || button.disabled) return;
    shown = button.dataset.section;
    render();
  });
  // On ArrowDown in the field, searcher.js marks the first result and moves focus into the search
  // icon, which is hidden from 900 px, so focus stays in the field and the next ArrowDown starts
  // over. This listener runs after searcher.js's and takes focus out of the field itself.
  const field = document.getElementById("mdbook-searchbar");
  document.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" && document.activeElement === field && list.querySelector("li.focus")) field.blur();
  });
  // searcher.js opens the focused result on Enter anywhere on the page: on a chip, Enter picks the chip.
  chips.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") e.stopPropagation(); });
})();
