#!/usr/bin/env python3
"""Fill the key tables of the reference pages from the JSON schemas the Rust doc comments make.

Each block between `<!-- keys: NAME -->` and `<!-- /keys -->` in a page of PAGES becomes the table
of NAME: `top` for the schema's own keys, or else one of its definitions. Run it after
`PRIORY_UPDATE_SCHEMAS=1 cargo test -p priory --test schemas` changes a schema. `--check` writes
nothing and exits 1 when a page differs.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Each page whose key tables come from a schema, with that schema.
PAGES = {
    "docs/reference/lanes.md": "docs/schemas/config/lanes.json",
}
BLOCK = re.compile(r"<!-- keys: (\w+) -->\n.*?<!-- /keys -->", re.S)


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


def main(check):
    stale = []
    for page, schema in PAGES.items():
        path = ROOT / page
        text = path.read_text(encoding="utf-8")
        filled = fill(text, json.loads((ROOT / schema).read_text(encoding="utf-8")))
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
