#!/usr/bin/env python3
"""Fill the key tables of the reference pages from the JSON schemas the Rust doc comments make.

Each block between `<!-- keys: NAME -->` and `<!-- /keys -->` in a page of PAGES becomes the table
of NAME: `top` for the schema's own keys, or else one of its definitions. NAME reads the page's
first schema; `SCHEMA:NAME` reads another of its schemas, named by its file stem. Run it after
`PRIORY_UPDATE_SCHEMAS=1 cargo test -p priory --test schemas` changes a schema. `--check` writes
nothing and exits 1 when a page differs.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Each page whose key tables come from schemas, with those schemas, the page's own first.
PAGES = {
    "docs/reference/lanes.md": ["docs/schemas/config/lanes.json"],
    "docs/reference/factory.md": [
        "docs/schemas/config/factory.json",
        "docs/schemas/config/triage-cases.json",
        "docs/schemas/config/intake-cases.json",
        "docs/schemas/config/asks-cases.json",
    ],
    "docs/reference/workflows.md": ["docs/schemas/config/workflow.json"],
    "docs/reference/agents.md": ["docs/schemas/config/agent.json"],
}
# The string forms a page names by a word, by their schema pattern.
FORMS = {
    r"^0*[1-9][0-9]*[smhd]$": "duration",
    r"^0*[1-9][0-9]*[smh]$": "duration",
    r"^(?=[^KMGT]*[1-9])([0-9]+(\.[0-9]*)?|\.[0-9]+)(KB|MB|GB|TB)$": "size",
    r"^([01]?[0-9]|2[0-3]):[0-5][0-9]$": "`HH:MM`",
    r"^([01]?[0-9]|2[0-3]):[0-5][0-9]-([01]?[0-9]|2[0-3]):[0-5][0-9]$": "`HH:MM-HH:MM`",
}
BLOCK = re.compile(r"<!-- keys: (?:([\w-]+):)?(\w+) -->\n.*?<!-- /keys -->", re.S)


def resolve(node, definitions):
    """`node` with each `$ref`, and an `allOf` of one, replaced by what it names."""
    while True:
        if "$ref" in node:
            node = {**definitions[node["$ref"].split("/")[-1]], **{k: v for k, v in node.items() if k != "$ref"}}
        elif len(node.get("allOf", [])) == 1:
            node = {**node["allOf"][0], **{k: v for k, v in node.items() if k != "allOf"}}
        else:
            return node


def values(node):
    """The values an enum allows, or None for a node that is not one."""
    if "enum" in node:
        return [v for v in node["enum"] if v is not None]
    parts = node.get("oneOf") or node.get("anyOf") or []
    if not parts or "const" not in str(parts) and "enum" not in str(parts):
        return None
    found = []
    for part in parts:
        if part.get("type") == "null":
            continue
        if "const" in part:
            found.append(part["const"])
        elif "enum" in part:
            found += part["enum"]
        else:
            return None
    return found


def is_table(node, definitions):
    node = resolve(node, definitions)
    if values(node) is not None:
        return False
    return node.get("type") == "object" or any(is_table(part, definitions) for part in node.get("anyOf", []))


def either(words):
    return words[0] if len(words) == 1 else ", ".join(words[:-1]) + " or " + words[-1]


def kind(node, definitions):
    """The key's type as a page writes it, with its range."""
    node = resolve(node, definitions)
    allowed = values(node)
    if allowed is not None:
        return either([f"`{value}`" for value in allowed])
    parts = [resolve(part, definitions) for part in node.get("oneOf", []) + node.get("anyOf", [])]
    parts = [part for part in parts if part.get("type") != "null"]
    if len(parts) > 1:
        return either([kind(part, definitions) for part in parts])
    if len(parts) == 1 and "type" not in node:
        return kind(parts[0], definitions)
    types = node.get("type") or ""
    types = [t for t in (types if isinstance(types, list) else [types]) if t != "null"]
    name = types[0] if types else "any"
    if name == "string":
        name = FORMS.get(node.get("pattern"), name)
    if name == "array":
        items = node.get("items", {})
        name = "array of tables" if is_table(items, definitions) else f"array of {plural(kind(items, definitions))}"
    elif name == "object":
        entries = node.get("additionalProperties")
        name = "table of tables" if isinstance(entries, dict) and is_table(entries, definitions) else "table"
    low, high = node.get("minimum"), node.get("maximum")
    if low is not None and high is not None:
        return f"{name}, {low} to {high}"
    if low is not None:
        return f"{name}, at least {low}"
    return name


def plural(name):
    """An array's item type as a page writes it: `strings`, `lane or trigger values`."""
    if name.startswith("`") or " or " in name:
        return f"{name} values"
    return f"{name}s"


def table(node, definitions):
    rows = ["| Key | Type | Required | Meaning |", "| --- | ---- | -------- | ------- |"]
    required = node.get("required", [])
    for key, prop in node["properties"].items():
        meaning = " ".join(prop.get("description", "").split()).replace("|", "\\|")
        kinds = kind(prop, definitions).replace("|", "\\|")
        rows.append(f"| `{key}` | {kinds} | {'yes' if key in required else 'no'} | {meaning} |")
    return "\n".join(rows)


def fill(page, schemas):
    """`page` with each key block holding the table its schema gives. `schemas` maps each schema's
    file stem to it, the page's own first."""
    first = next(iter(schemas))

    def block(match):
        stem, name = match[1] or first, match[2]
        schema = schemas[stem]
        definitions = schema.get("definitions", {})
        node = schema if name == "top" else definitions[name]
        label = name if stem == first else f"{stem}:{name}"
        return f"<!-- keys: {label} -->\n{table(node, definitions)}\n<!-- /keys -->"

    filled, count = BLOCK.subn(block, page)
    if not count:
        raise ValueError("the page has no `<!-- keys: NAME -->` block")
    return filled


def load(paths):
    """Each schema of `paths`, by its file stem."""
    return {Path(path).stem: json.loads((ROOT / path).read_text(encoding="utf-8")) for path in paths}


def main(check):
    stale = []
    for page, schemas in PAGES.items():
        path = ROOT / page
        text = path.read_text(encoding="utf-8")
        filled = fill(text, load(schemas))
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
