#!/usr/bin/env python3
"""Fill the reference pages from the JSON the Rust code makes.

Each block between `<!-- keys: NAME -->` and `<!-- /keys -->` in a page of PAGES becomes the table
of NAME: `top` for the schema's own keys, or else one of its definitions. The blocks between
`<!-- commands: groups -->` or `<!-- commands: each -->` and `<!-- /commands -->` of COMMANDS' page
become the group tables or every command's section, from the table that `priory help --json`
prints. Run it after
`PRIORY_UPDATE_SCHEMAS=1 cargo test -p priory --test schemas` changes a schema or that table.
`--check` writes nothing and exits 1 when a page differs.
"""

import json
import posixpath
import re
import sys
from pathlib import Path

from build import headings, title_of

ROOT = Path(__file__).resolve().parent.parent
# Each page whose key tables come from a schema, with that schema.
PAGES = {
    "docs/reference/lanes.md": "docs/schemas/config/lanes.json",
}
BLOCK = re.compile(r"<!-- keys: (\w+) -->\n.*?<!-- /keys -->", re.S)
# The command reference, with the table it is built from.
COMMANDS = ("docs/reference/cli.md", "docs/schemas/cli.json")
COMMANDS_BLOCK = re.compile(r"<!-- commands: (groups|each) -->\n.*?<!-- /commands -->", re.S)
# Each anchor of the page before it was built from the table, with the group or command it now
# leads to, so links from outside keep working.
OLD_ANCHORS = {
    "the-factory": "Set up",
    "the-processes": "intake",
    "asking-for-work": "add",
    "the-desk-and-its-asks": "desk",
    "tasks": "tasks",
    "listings-of-the-state": "inbox",
    "columns": "inbox",
    "reports-and-measures": "report",
    "commands-a-run-calls": "Called by runs and the daemon",
}


def is_table(node):
    return "$ref" in node or node.get("type") == "object" or any(map(is_table, node.get("anyOf", [])))


def kind(node):
    """The key's type as a page writes it, with its range."""
    types = node.get("type") or ("table" if is_table(node) else "")
    types = [t for t in (types if isinstance(types, list) else [types]) if t != "null"]
    name = types[0] if types else "any"
    if name == "array":
        name = "array of tables" if is_table(node.get("items", {})) else f"array of {kind(node.get('items', {}))}s"
    elif name == "object":
        values = node.get("additionalProperties")
        name = "table of tables" if isinstance(values, dict) and is_table(values) else "table"
    low, high = node.get("minimum"), node.get("maximum")
    if low is not None and high is not None:
        return f"{name}, {low} to {high}"
    if low is not None:
        return f"{name}, at least {low}"
    return name


def table(node):
    rows = ["| Key | Type | Required | Meaning |", "| --- | ---- | -------- | ------- |"]
    required = node.get("required", [])
    for key, prop in node["properties"].items():
        meaning = " ".join(prop.get("description", "").split()).replace("|", "\\|")
        rows.append(f"| `{key}` | {kind(prop)} | {'yes' if key in required else 'no'} | {meaning} |")
    return "\n".join(rows)


def fill(page, schema):
    """`page` with each key block holding the table its schema gives."""

    def block(match):
        name = match[1]
        node = schema if name == "top" else schema["definitions"][name]
        return f"<!-- keys: {name} -->\n{table(node)}\n<!-- /keys -->"

    filled, count = BLOCK.subn(block, page)
    if not count:
        raise ValueError("the page has no `<!-- keys: NAME -->` block")
    return filled


def cell(text):
    return " ".join(text.split()).replace("|", "\\|")


def prose(text):
    """`text` as Markdown that shows it as written: outside code, a flag becomes code, so no `--`
    turns into a dash, and a `<` cannot open an HTML tag."""
    parts = re.split(r"(`[^`]*`)", text)
    for i in range(0, len(parts), 2):
        part = re.sub(r"(?<![\w-])(--?[a-z][\w-]*(?: [A-Z][A-Z_]*\b)?)", r"`\1`", parts[i])
        parts[i] = part.replace("<", "&lt;")
    return "".join(parts)


def heading(verb):
    return f"`priory {verb}`"


def anchor(verb):
    """The id mdBook gives the heading of `verb`."""
    return headings(f"# {heading(verb)}")[0][1]


def see_link(path, page):
    """A Markdown link from `page` to `path`, a docs page with its anchor, titled by its headings."""
    file, _, fragment = path.partition("#")
    docs = f"docs/{file}"
    if not (ROOT / docs).is_file():
        raise ValueError(f"{page} names {path}, which is no docs page")
    title = title_of(docs)
    if fragment:
        found = [text for _, id, text in headings((ROOT / docs).read_text(encoding="utf-8")) if id == fragment]
        if not found:
            raise ValueError(f"{page} names {path}, whose page has no such heading")
        section = found[0].replace("<", "&lt;").replace("[", "\\[").replace("]", "\\]")
        title = f"{title}: {section}"
    if docs == page:
        return f"[{title}](#{fragment})"
    target = posixpath.relpath(docs, posixpath.dirname(page))
    return f"[{title}]({target}{'#' + fragment if fragment else ''})"


def listed(items):
    return items[0] if len(items) == 1 else f"{', '.join(items[:-1])} and {items[-1]}"


def commands(table, page, part):
    """The command reference's `part`: `groups`, a table of each group, or `each`, every command's
    usage, text, flags and pages."""
    old = {}
    for name, place in OLD_ANCHORS.items():
        old.setdefault(place, []).append(f'<a id="{name}"></a>')
    old = {place: [" ".join(tags), ""] for place, tags in old.items()}
    out = []
    for group in table["groups"]:
        out += old.get(group["title"], []) + [f"## {group['title']}", "", "| Command | What it does |", "| ------- | ------------ |"]
        out += [f"| [{heading(c['verb'])}](#{anchor(c['verb'])}) | {cell(prose(c['summary']))} |" for c in group["commands"]]
        out.append("")
    if part == "groups":
        return "\n".join(out)
    out = ["## Each command", ""]
    for group in table["groups"]:
        for c in group["commands"]:
            out += old.get(c["verb"], []) + [f"### {heading(c['verb'])}", ""]
            out += [f"- `{line}`" for line in c["usage"]] + [""]
            for paragraph in c["about"]:
                out += [prose(paragraph), ""]
            if c["flags"]:
                out += ["| Flag | Meaning |", "| ---- | ------- |"]
                out += [f"| `{cell(flag)}` | {cell(prose(meaning[:1].upper() + meaning[1:]))} |" for flag, meaning in c["flags"]]
                out.append("")
            if c["see"]:
                out += [f"See {listed([see_link(path, page) for path in c['see']])}.", ""]
    return "\n".join(out)


def fill_commands(page, table, path=COMMANDS[0]):
    """`page` with each commands block holding its part of every command of `table`."""

    def block(match):
        return f"<!-- commands: {match[1]} -->\n{commands(table, path, match[1])}<!-- /commands -->"

    filled, count = COMMANDS_BLOCK.subn(block, page)
    if not count:
        raise ValueError("the page has no `<!-- commands: groups -->` or `<!-- commands: each -->` block")
    return filled


def main(check):
    stale = []
    sources = [(page, schema, fill) for page, schema in PAGES.items()] + [(*COMMANDS, fill_commands)]
    for page, schema, filler in sources:
        path = ROOT / page
        text = path.read_text(encoding="utf-8")
        filled = filler(text, json.loads((ROOT / schema).read_text(encoding="utf-8")))
        if filled == text:
            continue
        stale.append(page)
        if not check:
            path.write_text(filled, encoding="utf-8")
    for page in stale:
        print(f"{page} differs from its schema" if check else f"filled {page}")
    return 1 if check and stale else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:] == ["--check"]))
