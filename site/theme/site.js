"use strict";

// mdBook's searcher.js calls this book.js helper, which this theme does not load.
function mdbook_something_else_has_focus(e) {
  const target = e.composedPath()[0] || e.target;
  return /^(?:input|select|textarea)$/i.test(target.nodeName);
}

(function () {
  const html = document.documentElement;
  const dark = window.matchMedia("(prefers-color-scheme: dark)");

  // Light and dark: follow the system until the person picks one, then keep it on this device.
  const modeButton = document.getElementById("mode-toggle");
  const isDark = () => html.dataset.mode === "dark" || (html.dataset.mode === "system" && dark.matches);
  const labelMode = () => {
    modeButton.setAttribute("aria-label", isDark() ? "Switch to light mode" : "Switch to dark mode");
  };
  modeButton.addEventListener("click", () => {
    html.dataset.mode = isDark() ? "light" : "dark";
    try { localStorage.setItem("priory-docs-mode", html.dataset.mode); } catch (e) {}
    labelMode();
  });
  dark.addEventListener("change", labelMode);
  labelMode();

  // The navigation opens as a full sheet below 900 px.
  // While it is open, everything it covers is inert, so focus stays in the sheet.
  const navButton = document.getElementById("nav-toggle");
  const nav = document.getElementById("mdbook-sidebar");
  const covered = [document.getElementById("mdbook-content"), document.querySelector("footer"), document.querySelector(".toc")];
  const compact = window.matchMedia("(max-width: 899px)");
  const setNav = (open) => {
    html.classList.toggle("nav-open", open);
    covered.forEach((el) => { if (el) el.inert = open; });
    navButton.setAttribute("aria-expanded", String(open));
    navButton.setAttribute("aria-label", open ? "Close the navigation" : "Open the navigation");
    const current = nav.querySelector('a[aria-current="page"]') || nav.querySelector("a");
    if (open && current) {
      current.focus({ preventScroll: true });
      current.scrollIntoView({ block: "center" });
    }
  };
  navButton.addEventListener("click", () => setNav(!html.classList.contains("nav-open")));
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || !html.classList.contains("nav-open")) return;
    setNav(false);
    navButton.focus();
  });
  compact.addEventListener("change", () => { if (!compact.matches) setNav(false); });

  // The search index loads on first focus, without the jump to the top that mdBook's toggle does.
  const searchbar = document.getElementById("mdbook-searchbar");
  const searchWrap = document.getElementById("mdbook-search-wrapper");
  const searchToggle = document.getElementById("mdbook-search-toggle");
  if (searchbar && searchToggle) {
    searchbar.addEventListener("focus", () => {
      if (!searchWrap.classList.contains("hidden")) return;
      const y = window.scrollY;
      searchToggle.click();
      window.scrollTo(0, y);
    });
    // Ctrl K or Cmd K opens search from anywhere, as / and s do in searcher.js.
    document.addEventListener("keydown", (e) => {
      if (e.key.toLowerCase() !== "k" || !(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
      e.preventDefault();
      if (searchWrap.classList.contains("hidden")) searchToggle.click();
      searchbar.focus();
      searchbar.select();
    });
  }

  // Code colour: mdBook's bundled highlight.js, for the blocks that name a language other than text.
  if (window.hljs) {
    document.querySelectorAll('main pre code[class*="language-"]:not(.language-text, .language-mermaid)').forEach((code) => window.hljs.highlightBlock(code));
  }

  // Copy buttons on code blocks, once the script can reach the clipboard.
  if (navigator.clipboard) document.querySelectorAll("main pre").forEach((pre) => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "iconbtn copy";
    button.setAttribute("aria-label", "Copy the code");
    button.innerHTML = '<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>';
    button.addEventListener("click", () => {
      const say = (label) => {
        button.setAttribute("aria-label", label);
        setTimeout(() => button.setAttribute("aria-label", "Copy the code"), 2000);
      };
      navigator.clipboard.writeText(pre.querySelector("code").textContent)
        .then(() => say("Copied"), () => say("Could not copy: the browser blocked the clipboard"));
    });
    pre.prepend(button);
  });

  // Copy as Markdown: build.py writes each page's source beside it as <page>.md.txt.
  const copyMarkdown = document.querySelector(".copy-md");
  if (copyMarkdown && navigator.clipboard) {
    const label = copyMarkdown.querySelector("span");
    const say = (text) => {
      label.textContent = text;
      setTimeout(() => { label.textContent = "Copy as Markdown"; }, 2000);
    };
    const source = () => fetch(copyMarkdown.dataset.markdown).then((r) => {
      if (!r.ok) throw new Error(r.statusText);
      return r.text();
    });
    copyMarkdown.addEventListener("click", () => {
      // Safari keeps the click's permission only when the clipboard write starts before the fetch ends.
      const write = window.ClipboardItem
        ? navigator.clipboard.write([new ClipboardItem({ "text/plain": source().then((t) => new Blob([t], { type: "text/plain" })) })])
        : source().then((t) => navigator.clipboard.writeText(t));
      write.then(() => say("Copied"), () => say("Could not copy the page"));
    });
    copyMarkdown.hidden = false;
  }

  // A wide drawing or chart says it scrolls only when it is wider than its box.
  const markWide = () => document.querySelectorAll('.wide, .prose p:has(img[src*="images/diagrams/"])').forEach((box) => {
    box.toggleAttribute("data-overflows", box.scrollWidth > box.clientWidth + 1);
  });
  markWide();
  window.addEventListener("resize", markWide, { passive: true });

  // Charts: the web view's chart.js draws each mermaid fence in the page's colours. Its source
  // stays below, folded, and the page's "In words" list serves a reader without JavaScript.
  const fences = [...document.querySelectorAll("main pre > code.language-mermaid")];
  if (fences.length) {
    const charts = fences.map((code) => {
      const pre = code.parentElement;
      const figure = document.createElement("figure");
      figure.className = "chart";
      const details = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = "Chart source";
      pre.replaceWith(figure);
      details.append(summary, pre);
      figure.append(details);
      return { figure, details, source: code.textContent };
    });
    let module;
    const draw = () => {
      module = module || import(`${path_to_root}assets/chart.js`);
      module.then(({ render }) => Promise.all(charts.map(async (chart) => {
        const drawn = await render(chart.source, 0);
        chart.figure.querySelector(":scope > .wide, :scope > .chart-error")?.remove();
        if (chart.url) URL.revokeObjectURL(chart.url);
        chart.url = drawn.url;
        if (drawn.error) {
          const note = document.createElement("p");
          note.className = "chart-error";
          note.textContent = `This chart does not draw: ${drawn.error}.`;
          chart.details.open = true;
          chart.figure.prepend(note);
          return;
        }
        const img = document.createElement("img");
        Object.assign(img, { src: drawn.url, alt: drawn.alt, width: drawn.width, height: drawn.height });
        const box = document.createElement("div");
        box.className = "wide";
        box.append(img);
        chart.figure.prepend(box);
      }))).then(markWide, () => {
        charts.forEach((chart) => { chart.details.open = true; });
      });
    };
    draw();
    modeButton.addEventListener("click", draw);
    dark.addEventListener("change", () => { if (html.dataset.mode === "system") draw(); });
  }

  if (html.classList.contains("is-home")) return;

  // Tables: a box that scrolls on its own, and reference tables that stack on a phone.
  // The hand-kept tables add Default and Example; the tables site/reference.py builds have neither.
  const REF = /^key,type,required,(default,)?meaning(,example)?$/;
  document.querySelectorAll(".prose table").forEach((table) => {
    let box = table.parentElement;
    if (!box.classList.contains("table-wrapper")) {
      box = document.createElement("div");
      table.replaceWith(box);
      box.append(table);
    }
    box.classList.add("tbl");
    const heads = [...table.querySelectorAll("thead th")].map((th) => th.textContent.trim().toLowerCase());
    if (!REF.test(heads.join(","))) return;
    box.classList.add("ref");
    if (heads.length === 4) box.classList.add("ref-short");
    table.querySelectorAll("tbody tr").forEach((row) => {
      const required = row.children[2];
      if (required && required.textContent.trim() === "no") required.classList.add("opt");
    });
  });

  // On this page: build.py writes the list; this marks the heading the reader is at.
  const list = document.querySelector(".toc ul");
  if (!list) return;
  const target = (a) => document.getElementById(a.getAttribute("href").slice(1));
  const links = [...list.querySelectorAll("a")].filter(target);
  const headings = links.map(target);
  const markCurrent = () => {
    const line = 120;
    let current = 0;
    headings.forEach((h, i) => { if (h.getBoundingClientRect().top < line) current = i; });
    if (window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2) current = headings.length - 1;
    links.forEach((a, i) => {
      if (i === current) a.setAttribute("aria-current", "true");
      else a.removeAttribute("aria-current");
    });
  };
  document.addEventListener("scroll", markCurrent, { passive: true });
  markCurrent();
})();
