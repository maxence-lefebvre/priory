#!/usr/bin/env python3
"""Stage the repository's Markdown as an mdBook book in site/build.

Copies each page that site/sections.py places to its address in site/build/src, writes SUMMARY.md,
builds the home page from site/home.md, and points links to files outside the book at GitHub.
Beside each page it writes the page's source as `<page>.md.txt`, for the Copy as Markdown button.
It writes site/build/book.toml with a redirect from each page's old address, and the theme with
the tabs, the sidebar, the crumbs and "On this page" written out, so they need no script.
Build the site with `mdbook build site/build`. Run `build.py diagrams` to copy the Slate colours
into docs/images/diagrams.
"""

import html
import json
import os
import re
import shutil
import sys
from collections import namedtuple
from pathlib import Path

from sections import FOLDERS, MERGED, SECTIONS, TABS, UNSEARCHED

REPO = "https://github.com/maxence-lefebvre/priory"
ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site"

# The target only: a link's text may wrap onto an earlier line or hold brackets of its own.
LINK = re.compile(r"(\]\()([^)\s]+)((?:\s+\"[^\"]*\")?\))")
# A link whose text is only a file name, such as [`waits.md`](waits.md): the site shows the page's title.
NAMED = re.compile(r"(?<!!)\[(`?)([\w.-]+\.md)\1\](?=\(([^)\s]+)[\s)])")
REF_DEF = re.compile(r"^( {0,3}\[[^\]]+\]:\s+)(\S+)(.*)$", re.M)
FENCE = re.compile(r"`{3,}|~{3,}")
LIST_ITEM = re.compile(r"([-*+]|\d{1,9}[.)])( +|$)")
BLOCK_BREAK = re.compile(r"^ {0,3}(#{1,6}(\s|$)|([-*_])( *\3){2,} *$)")
CODE_SPAN = re.compile(r"`+[^`]*`+")
INCLUDE = re.compile(r"<!-- include (\S+) \"([^\"]+)\" -->")
ATX = re.compile(r"^ {0,3}(#{1,6})(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$")

Page = namedtuple("Page", "path staged section group")
# The label beside the crumbs: a page's own, else its section's.
KINDS = {"GETTING_STARTED.md": "Tutorial", "docs/letting-github-start-tasks.md": "Tutorial", "Start": "How-to", "Guides": "How-to", "Reference": "Reference",
         "Concepts": "Explanation", "Project": "Project"}
ICON_EDIT = '<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><path d="M21.17 6.81a1 1 0 0 0-3.99-3.99L3.84 16.17a2 2 0 0 0-.5.83l-1.32 4.35a.5.5 0 0 0 .62.62l4.35-1.32a2 2 0 0 0 .83-.5z"></path></svg>'
# The phone's bottom bar draws each section with the drawing's icon.
TAB_ICONS = {
    "Start": '<path d="M5 3v18M5 4h12l-2 4 2 4H5"></path>',
    "Guides": '<path d="M4 6h16M4 12h16M4 18h10"></path>',
    "Reference": '<rect x="4" y="4" width="16" height="16" rx="2"></rect><path d="M4 10h16M10 10v10"></path>',
    "Concepts": '<circle cx="6" cy="6" r="2.5"></circle><circle cx="18" cy="12" r="2.5"></circle><circle cx="6" cy="18" r="2.5"></circle><path d="M8.5 6.5 15.5 11M8.5 17.5l7-4.5"></path>',
}
ICON_LIST = '<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><path d="M3 12h.01M3 18h.01M3 6h.01M8 12h13M8 18h13M8 6h13"></path></svg>'

WEB_DIST = ROOT / "crates" / "priory-core" / "web" / "dist"
# A diagram is an <img>, so it cannot read the page's tokens: each SVG keeps a copy of these Slate
# colours, as `--diagram-name: light` and the same names for dark. `build.py diagrams` rewrites them.
DIAGRAMS = ROOT / "docs" / "images" / "diagrams"
DIAGRAM_TOKENS = {
    "surface": "surface", "raised": "raised", "line": "line", "edge": "control-line",
    "text": "text", "text-2": "text-2", "text-3": "text-3", "action": "action",
    "action-soft": "action-soft", "wait": "wait", "danger": "danger-text",
}
PALETTE = re.compile(r"svg \{ --surface:[^}]*\}")


def title_of(path):
    for line in (ROOT / path).read_text(encoding="utf-8").splitlines():
        if line.startswith("# "):
            return line[2:].strip()
    return Path(path).stem


def readme_order(folder):
    readme = ROOT / folder / "README.md"
    if not readme.exists():
        return []
    names = re.findall(r"\]\(([a-z0-9-]+\.md)[)#]", readme.read_text(encoding="utf-8"))
    return [f"{folder}/{name}" for name in dict.fromkeys(names) if (ROOT / folder / name).exists()]


def staged_path(folder, name):
    """Return where a page named `name` in a section's folder is staged: an empty name is the index."""
    if name == "" or name.endswith("/"):
        return f"{folder}/{name}index.md"
    return f"{folder}/{name}.md"


def pages():
    """Return every page of the site in its order, each with its section, group and staged path."""
    groups, order = {}, []
    for section, folder, _, entries in SECTIONS:
        for group, listed in entries:
            if group in groups:
                sys.exit(f"build.py: two groups are named {group}")
            groups[group] = (section, folder, [(p, staged_path(folder, n)) for p, n in listed])
            order.append(group)
    placed = {p for _, _, listed in groups.values() for p, _ in listed}
    for directory, (group, prefix) in FOLDERS.items():
        _, folder, listed = groups[group]
        found = readme_order(directory) + sorted(p.relative_to(ROOT).as_posix() for p in (ROOT / directory).glob("*.md"))
        for path in dict.fromkeys(found):
            if path not in placed:
                listed.append((path, staged_path(folder, prefix + Path(path).stem)))
                placed.add(path)
    loose = sorted(p.relative_to(ROOT).as_posix() for p in (ROOT / "docs").glob("*.md"))
    missing = [p for p in loose if p not in placed]
    if missing:
        sys.exit(f"build.py: place these pages in site/sections.py: {', '.join(missing)}")
    out = [Page(path, staged, groups[g][0], g) for g in order for path, staged in groups[g][2]]
    staged = [p.staged for p in out]
    if len(set(staged)) != len(staged):
        sys.exit("build.py: two pages share an address in site/sections.py")
    return out


def addresses(site_pages):
    """Return {repository path: staged path}, with the README as the home page."""
    return {"README.md": "index.md", **{p.path: p.staged for p in site_pages}}


def html_of(staged):
    return staged[:-3] + ".html"


def redirects(site_pages):
    """Return {old address: new address relative to it}, for each page and each merged page."""
    where = addresses(site_pages)
    moves = [(html_of(p.path), html_of(p.staged)) for p in site_pages]
    moves += [(old, f"{html_of(where[page])}#{anchor}") for old, page, anchor in MERGED]
    return {f"/{old}": os.path.relpath(new, Path(old).parent.as_posix()) for old, new in moves}


def book_toml(site_pages):
    """Return site/book.toml with the redirects, and the landing and folders left out of search."""
    lines = [(SITE / "book.toml").read_text(encoding="utf-8").rstrip(), "", "[output.html.redirect]"]
    lines += [f"{json.dumps(old)} = {json.dumps(new)}" for old, new in redirects(site_pages).items()]
    lines += ["", "[output.html.search.chapter]"]
    lines += [f"{json.dumps(folder)} = {{ enable = false }}" for name, folder, _, _ in SECTIONS if name in UNSEARCHED]
    # The landing only repeats other pages: its "Install" heading would outrank the install guide.
    lines += ['"index.md" = { enable = false }']
    return "\n".join(lines) + "\n"


def summary(site_pages):
    lines = ["# Summary", "", "[Overview](index.md)", ""]
    for name, _, _, _ in SECTIONS:
        lines += [f"# {name}", ""]
        lines += [f"- [{title_of(p.path)}]({p.staged})" for p in site_pages if p.section == name]
        lines.append("")
    return "\n".join(lines)


def plain_heading(text):
    """Return a Markdown heading's text as mdBook renders it, without the markup."""
    spans = []

    def keep(m):
        code = m[0].strip("`")
        spans.append(code[1:-1] if len(code) > 2 and code[0] == code[-1] == " " else code)
        return f"\0{len(spans) - 1}\0"

    text = CODE_SPAN.sub(keep, text)
    text = re.sub(r"!?\[([^\]]*)\](?:\([^)]*\)|\[[^\]]*\])", r"\1", text)
    text = re.sub(r"<[^>]+>", "", text)
    text = re.sub(r"\\([!-/:-@\[-`{-~])", lambda m: "\1" if m[1] in "*_" else m[1], text)
    text = re.sub(r"\*+|(?<![^\W_])_+|_+(?![^\W_])", "", text).replace("\1", "")
    text = re.sub(r"\0(\d+)\0", lambda m: spans[int(m[1])], text)
    return html.unescape(text).strip()


def heading_id(text):
    """Return mdBook's id for a heading's text: letters, digits, - and _, spaces as -."""
    return "".join(
        (c.lower() if c.isascii() else c) if c.isalnum() or c in "-_" else "-" if c.isspace() else ""
        for c in text
    )


def headings(text):
    """Return [(level, id, text)] for a page's ATX headings, with the ids mdBook gives them."""
    lines, seen, out = text.split("\n"), {}, []
    for line, code in zip(lines, code_lines(lines)):
        m = None if code else ATX.match(line)
        if not m:
            continue
        plain = plain_heading(m[2] or "")
        base = heading_id(plain)
        count = seen.get(base, 0)
        seen[base] = count + 1
        out.append((len(m[1]), base if count == 0 else f"{base}-{count}", plain))
    return out


def hbs(text):
    """Escape text for the page template: HTML, and Handlebars' braces."""
    return html.escape(text, quote=True).replace("{{", "\\{{")


def title_html(path):
    return CODE_SPAN.sub(lambda m: f"<code>{m[0].strip('`').strip()}</code>", hbs(title_of(path)))


def on_this_page(text):
    """Return the page's h2 and h3 headings as (level, id, text), or none when it has fewer than two."""
    found = [h for h in headings(text) if h[0] in (2, 3)]
    return found if len(found) >= 2 else []


def toc_items(entries):
    return "".join(
        f'<li{" class=\"sub\"" if level == 3 else ""}><a href="#{anchor}">{html.escape(text)}</a></li>'
        for level, anchor, text in entries
    )


def when(paths, body):
    """Return a template block that renders `body` only on the pages staged at `paths`."""
    tests = [f'(eq path {json.dumps(p)})' for p in paths]
    test = tests[0] if len(tests) == 1 else f"(or {' '.join(tests)})"
    return f"{{{{#if {test}}}}}{body}{{{{/if}}}}"


def theme_page(site_pages, tocs):
    """Return site/theme/index.hbs with its markers replaced by the tabs, bottom bar, sidebar, crumbs and lists."""
    where = addresses(site_pages)
    landing = lambda section: next(where[first] for name, _, first, _ in SECTIONS if name == section)
    link = lambda staged: f"{{{{ path_to_root }}}}{html_of(staged)}"
    in_section = lambda name: [p.staged for p in site_pages if p.section == name]
    tabs = "".join(
        f'<a href="{link(landing(name))}"{when(in_section(name), " aria-current=\"true\"")}>{name}</a>' for name in TABS
    )
    # The phone's bottom bar. Each link names its folder, so site.js can sort search results by section.
    folder_of = {name: folder for name, folder, _, _ in SECTIONS}
    tabbar = "".join(
        f'<a href="{link(landing(name))}" data-folder="{folder_of[name]}"{when(in_section(name), " aria-current=\"true\"")}>'
        f'<svg class="i" viewBox="0 0 24 24" aria-hidden="true">{TAB_ICONS[name]}</svg>{name}</a>'
        for name in TABS
    )
    left_out = [
        f'<a href="{link(next(p.staged for p in site_pages if p.group == group))}">{group.lower()}</a>'
        for name, _, _, entries in SECTIONS if name in UNSEARCHED for group, _ in entries
    ]
    unsearched = ", ".join(left_out[:-1]) + " and " + left_out[-1] if len(left_out) > 1 else left_out[0]
    sidebar = []
    for name, _, _, entries in SECTIONS:
        groups = []
        for group, _ in entries:
            members = [p for p in site_pages if p.group == group]
            items = "".join(
                f'<li><a href="{link(p.staged)}"{when([p.staged], " aria-current=\"page\"")}>{title_html(p.path)}</a></li>'
                for p in members
            )
            opened = " open" if len(entries) == 1 else when([p.staged for p in members], " open")
            groups.append(f'<details{opened}><summary>{hbs(group)}<span class="n">{len(members)}</span></summary><ul>{items}</ul></details>')
        sidebar.append(when(in_section(name), f'<p class="section">{name}</p>' + "".join(groups)))
    crumbs = []
    for p in site_pages:
        kind = KINDS.get(p.path, KINDS.get(p.section))
        crumbs.append(when([p.staged], (
            f'<a href="{link(landing(p.section))}">{p.section}</a><span aria-hidden="true">/</span><span>{hbs(p.group)}</span>'
            + (f'<span class="kind">{kind}</span>' if kind else "")
            + f'<a class="edit" href="{REPO}/edit/main/{p.path}" rel="edit">{ICON_EDIT}Edit on GitHub</a>'
        )))
    listed = [p for p in site_pages if tocs.get(p.path)]
    asides = [
        when([p.staged], f'<aside class="toc" aria-labelledby="toc-title"><h2 id="toc-title">On this page</h2><ul>{toc_items(tocs[p.path])}</ul></aside>')
        for p in listed
    ]
    # Folded above the page below 1200 px. It stays out of the Markdown, so search does not index it.
    folded = [
        when([p.staged], f'<details class="toc-inline"><summary>{ICON_LIST}On this page</summary><ul>{toc_items([e for e in tocs[p.path] if e[0] == 2])}</ul></details>')
        for p in listed
    ]
    first = lambda group: next(p.staged for p in site_pages if p.group == group)
    project = "".join(f'<a href="{link(first(group))}">{group}</a>' for group, _ in next(e for n, _, _, e in SECTIONS if n == "Project"))
    page = (SITE / "theme" / "index.hbs").read_text(encoding="utf-8")
    parts = {
        "tabs": f'<nav class="tabs" aria-label="Sections">{tabs}</nav>',
        "sidebar": "".join(sidebar),
        "crumbs": "".join(crumbs),
        "toc": "".join(asides),
        "toc-inline": "".join(folded),
        "project": f'<nav class="project" aria-label="The project">{project}</nav>',
        "tabbar": f'<nav class="tabbar" aria-label="Sections">{tabbar}</nav>',
        "unsearched": f'<p class="results-foot">Search leaves out the {unsearched}. The footer links them too.</p>',
    }
    for marker, body in parts.items():
        if f"<!-- {marker} -->" not in page:
            raise ValueError(f"site/theme/index.hbs needs a <!-- {marker} --> marker")
        page = page.replace(f"<!-- {marker} -->", body)
    return page


def stage_markdown(out, site_pages):
    """Write each page's source Markdown beside its staged copy as `<page>.md.txt`, for Copy as Markdown."""
    for page in site_pages:
        target = out / f"{page.staged}.txt"
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text((ROOT / page.path).read_text(encoding="utf-8"), encoding="utf-8")


def resolve(path, source, where):
    """Return a relative link path's file and its repository path, or None outside the repository."""
    resolved = (ROOT / Path(source).parent / path).resolve()
    try:
        rel = resolved.relative_to(ROOT).as_posix()
    except ValueError:
        return None
    if resolved.is_dir() and f"{rel}/README.md" in where:
        rel = f"{rel}/README.md"
    return resolved, rel


def rewrite_target(target, source, where):
    """Map a link found in repository file `source` to a link that works from its staged copy.

    `where` maps each page's repository path to its staged path, as addresses() returns it.
    """
    if re.match(r"^[a-z][a-z0-9+.-]*:", target, re.I) or target.startswith("#"):
        return target
    path, _, fragment = target.partition("#")
    path, _, query = path.partition("?")
    found = resolve(path, source, where)
    if not found:
        return target
    resolved, rel = found
    suffix = (f"?{query}" if query else "") + (f"#{fragment}" if fragment else "")
    copied = rel.startswith("docs/") and resolved.is_file() and not rel.endswith(".md")
    if rel in where or copied:
        return os.path.relpath(where.get(rel, rel), Path(where[source]).parent.as_posix()) + suffix
    kind = "tree" if resolved.is_dir() else "blob"
    return f"{REPO}/{kind}/main/{rel}{suffix}"


def code_lines(lines):
    """Return, for each line, whether CommonMark reads it as code: in a fence or an indented block.

    An indented line is code only after a blank line or more code, and 4 columns past the content
    of the list item it sits in. Otherwise it continues a paragraph or a list item.
    """
    flags, fence, items, before = [], None, [], "blank"
    for line in lines:
        expanded = line.expandtabs(4)
        indent = len(expanded) - len(expanded.lstrip())
        if fence:
            mark = FENCE.match(expanded, indent)
            closes = mark and mark[0][0] == fence[0] and len(mark[0]) >= len(fence) and not line.strip(" `~")
            fence, kind = (None, "blank") if closes else (fence, "code")
            flags.append(True)
        elif not expanded.strip():
            kind = "blank"
            flags.append(False)
        else:
            if before == "blank":
                while items and indent < items[-1]:
                    items.pop()
            inner = indent - (items[-1] if items else 0)
            opener = FENCE.match(expanded, indent) if inner < 4 else None
            if before != "text" and inner >= 4:
                kind = "code"
            elif opener:
                fence, kind = opener[0], "code"
            else:
                breaks = BLOCK_BREAK.match(expanded)
                item = None if breaks else LIST_ITEM.match(expanded, indent)
                if item:
                    while items and indent < items[-1]:
                        items.pop()
                    gap = len(item[2]) if 1 <= len(item[2]) <= 4 else 1
                    items.append(indent + len(item[1]) + gap)
                kind = "blank" if breaks else "text"
            flags.append(kind == "code")
        before = kind
    return flags


def page_title(m, source, where):
    """Return a file-name link's text as the title of the page it links, or as it was."""
    target = m[3]
    if re.match(r"^[a-z][a-z0-9+.-]*:", target, re.I) or target.startswith("#"):
        return m[0]
    found = resolve(target.partition("#")[0].partition("?")[0], source, where)
    if not found or found[1] not in where or found[1] == "README.md":
        return m[0]
    return f"[{title_of(found[1])}]"


def rewrite_links(text, source, where):
    """Rewrite link targets outside code: fenced blocks, indented blocks and code spans.

    Each paragraph is read whole, since a code span or a link's text can wrap onto the next line.
    A link whose text is only a file name takes the title of the page it links.
    """
    swap = lambda m: m[1] + rewrite_target(m[2], source, where) + m[3]
    lines = text.split("\n")
    out, paragraph = [], []

    def outside_code(pattern, replace, joined):
        spans = [m.span() for m in CODE_SPAN.finditer(joined)]
        inside = lambda m: any(a <= m.start() < b for a, b in spans)
        return pattern.sub(lambda m: m[0] if inside(m) else replace(m), joined)

    def flush():
        joined = "\n".join(paragraph)
        joined = outside_code(NAMED, lambda m: page_title(m, source, where), joined)
        joined = outside_code(LINK, swap, joined)
        out.extend(REF_DEF.sub(swap, joined).split("\n"))
        paragraph.clear()

    for line, code in zip(lines, code_lines(lines)):
        if code or not line.strip():
            if paragraph:
                flush()
            out.append(line)
        else:
            paragraph.append(line)
    if paragraph:
        flush()
    return "\n".join(out)


# A tutorial paragraph that opens with one of these bold labels starts a turn, drawn with the web
# view's mark for whose turn it is. The label stays in the text, so the page reads with no style.
TURN_MARKS = {
    "you": '<svg class="mk you" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="6.25"/></svg>',
    "world": '<svg class="mk world" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="6.25"/></svg>',
    "agent": '<svg class="mk agent" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 2a6 6 0 1 1-6 6"/></svg>',
    "done": '<svg class="mk done" viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8.5l3 3 6-7"/></svg>',
}
TURN = re.compile(r"\*\*(?:(Your turn(?:, once)?)|(Priory answers)|(The agent's turn)|(Done))\.\*\*")


def turns(text):
    """Wrap each turn in `<div class="turn ...">` with its mark: a paragraph that opens with a label,
    and what follows it up to the next label, heading or `---`. Code is never read as a label."""
    lines = text.split("\n")
    out, open_turn, before = [], False, ""
    for line, code in zip(lines, code_lines(lines)):
        label = None if code or before.strip() else TURN.match(line)
        if open_turn and not code and (label or BLOCK_BREAK.match(line)):
            out += ["", "</div>", ""]
            open_turn = False
        if label:
            kind = ("you", "world", "agent", "done")[label.lastindex - 1]
            out += [f'<div class="turn {kind}">{TURN_MARKS[kind]}', ""]
            open_turn = True
        out.append(line)
        before = line if not code else "code"
    if open_turn:
        out += ["", "</div>"]
    return "\n".join(out)


def section(path, heading):
    """Return the body under `## heading` in a repository file, or the intro before the first ##."""
    lines = (ROOT / path).read_text(encoding="utf-8").splitlines()
    if heading == "intro":
        start = next(i for i, l in enumerate(lines) if l.startswith("</h1>")) + 1
        # The README's tagline is the site's hero already: skip its paragraph.
        while start < len(lines) and not lines[start].strip():
            start += 1
        if start < len(lines) and lines[start].startswith("<!-- tagline"):
            while start < len(lines) and lines[start].strip():
                start += 1
    else:
        start = lines.index(f"## {heading}") + 1
    end = next((i for i in range(start, len(lines)) if lines[i].startswith("## ")), len(lines))
    return "\n".join(lines[start:end]).strip()


def home(where):
    """Return the home page: site/home.md, whose links are written from the repository root."""
    template = rewrite_links((SITE / "home.md").read_text(encoding="utf-8"), "README.md", where)
    return INCLUDE.sub(lambda m: rewrite_links(section(m[1], m[2]), m[1], where), template)


def slate_colors():
    """Return {token: (light, dark)} from the Slate block of design/tokens/themes.css, the site's theme."""
    css = (ROOT / "design" / "tokens" / "themes.css").read_text(encoding="utf-8")
    block = css[css.index('[data-theme="slate"] {'):]
    block = block[:block.index("}")]
    return {name: (light, dark) for name, light, dark in re.findall(r"--([\w-]+): light-dark\((#\w+), (#\w+)\)", block)}


def diagram_palette(text):
    """Return an SVG diagram's text with its light, then dark, palette copied from Slate."""
    colors = slate_colors()
    rules = iter(
        "svg { " + " ".join(f"--{name}: {colors[token][mode]};" for name, token in DIAGRAM_TOKENS.items()) + " }"
        for mode in (0, 1)
    )
    text, found = PALETTE.subn(lambda m: next(rules), text, count=2)
    if found != 2:
        raise ValueError("a diagram needs a light and a dark `svg { --surface: ... }` palette line")
    return text


def sync_diagrams():
    for svg in sorted(DIAGRAMS.glob("*.svg")):
        svg.write_text(diagram_palette(svg.read_text(encoding="utf-8")), encoding="utf-8")
        print(f"synced {svg.relative_to(ROOT)}")


def main():
    book = SITE / "build"
    out, theme = book / "src", book / "theme"
    if any(p.is_symlink() for p in (book, out, theme)):
        sys.exit("build.py: site/build, its src or its theme is a symlink; remove it before staging")
    if out.exists():
        shutil.rmtree(out)
    shutil.copytree(ROOT / "docs", out / "docs", ignore=shutil.ignore_patterns("*.md"))
    site_pages = pages()
    where = addresses(site_pages)
    tocs = {}
    for page in site_pages:
        text = (ROOT / page.path).read_text(encoding="utf-8")
        tocs[page.path] = on_this_page(text)
        target = out / page.staged
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(turns(rewrite_links(text, page.path, where)), encoding="utf-8")
    (out / "SUMMARY.md").write_text(summary(site_pages), encoding="utf-8")
    (out / "index.md").write_text(home(where), encoding="utf-8")
    (out / "404.md").write_text((SITE / "404.md").read_text(encoding="utf-8"), encoding="utf-8")
    stage_markdown(out, site_pages)
    theme.mkdir(parents=True, exist_ok=True)
    (theme / "index.hbs").write_text(theme_page(site_pages, tocs), encoding="utf-8")
    for name in ("site.css", "search.js", "site.js"):
        shutil.copy(SITE / "theme" / name, theme / name)
    (book / "book.toml").write_text(book_toml(site_pages), encoding="utf-8")
    assets = out / "assets"
    shutil.copytree(ROOT / "design" / "fonts", assets / "fonts", ignore=shutil.ignore_patterns("*.md"))
    shutil.copytree(ROOT / "design" / "tokens", assets / "tokens")
    for name in ("lockup.svg", "lockup-dark.svg", "favicon.svg", "apple-touch-icon.png"):
        shutil.copy(ROOT / "design" / "logo" / name, assets / name)
    # site.js imports the web view's chart.js to draw each mermaid fence; LICENSES.txt covers its bundle.
    for name in ("chart.js", "LICENSES.txt"):
        shutil.copy(WEB_DIST / name, assets / name)
    print(f"staged {len(site_pages) + 1} pages in {out.relative_to(ROOT)}")


if __name__ == "__main__":
    sync_diagrams() if sys.argv[1:] == ["diagrams"] else main()
