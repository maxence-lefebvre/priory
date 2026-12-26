"""The key tables of the reference pages hold what their schemas give."""

import json
import unittest

import reference


def schema_of(page):
    return json.loads((reference.ROOT / reference.PAGES[page]).read_text(encoding="utf-8"))


class KeyTables(unittest.TestCase):
    def test_each_page_holds_the_tables_its_schema_gives(self):
        for page in reference.PAGES:
            with self.subTest(page=page):
                text = (reference.ROOT / page).read_text(encoding="utf-8")
                self.assertEqual(
                    reference.fill(text, schema_of(page)), text,
                    f"{page} differs from its schema: run `python3 site/reference.py`",
                )

    def test_a_table_gives_a_keys_type_range_requirement_and_meaning(self):
        schema = {
            "required": ["lane"],
            "properties": {
                "lane": {"type": "string", "description": "The lane,\nexactly."},
                "weight": {"type": ["integer", "null"], "minimum": 1, "maximum": 10, "description": "A | weight."},
                "rules": {"type": "array", "items": {"$ref": "#/definitions/Rule"}},
                "tags": {"type": "array", "items": {"type": "string"}},
            },
        }
        self.assertEqual(
            reference.fill("<!-- keys: top -->\nold\n<!-- /keys -->", schema),
            "<!-- keys: top -->\n"
            "| Key | Type | Required | Meaning |\n"
            "| --- | ---- | -------- | ------- |\n"
            "| `lane` | string | yes | The lane, exactly. |\n"
            "| `weight` | integer, 1 to 10 | no | A \\| weight. |\n"
            "| `rules` | array of tables | no |  |\n"
            "| `tags` | array of strings | no |  |\n"
            "<!-- /keys -->",
        )


class Commands(unittest.TestCase):
    def test_the_command_page_holds_what_the_help_table_gives(self):
        page, table = reference.COMMANDS
        text = (reference.ROOT / page).read_text(encoding="utf-8")
        self.assertEqual(
            reference.fill_commands(text, json.loads((reference.ROOT / table).read_text(encoding="utf-8"))), text,
            f"{page} differs from {table}: run `python3 site/reference.py`",
        )

    def test_a_command_gets_a_row_an_anchor_its_usage_text_flags_and_linked_pages(self):
        table = {"groups": [{"title": "Set up", "commands": [{
            "verb": "check",
            "summary": "Checks | files",
            "usage": ["priory check [DIR] [--json]"],
            "about": ["Checks the files, with --json too.", "Exits 1 for <dir>, `<dir>` in code."],
            "flags": [["--json", "prints JSON"]],
            "see": ["reference/lanes.md", "reference/lanes.md#rule-keys"],
        }]}]}
        self.assertEqual(
            reference.fill_commands(
                "<!-- commands: groups -->\nold\n<!-- /commands -->\n\nKept.\n\n<!-- commands: each -->\nold\n<!-- /commands -->",
                table, "docs/reference/cli.md",
            ),
            "<!-- commands: groups -->\n"
            '<a id="the-factory"></a>\n\n'
            "## Set up\n\n"
            "| Command | What it does |\n| ------- | ------------ |\n"
            "| [`priory check`](#priory-check) | Checks \\| files |\n"
            "<!-- /commands -->\n\nKept.\n\n<!-- commands: each -->\n"
            "## Each command\n\n"
            "### `priory check`\n\n"
            "- `priory check [DIR] [--json]`\n\n"
            "Checks the files, with `--json` too.\n\nExits 1 for &lt;dir>, `<dir>` in code.\n\n"
            "| Flag | Meaning |\n| ---- | ------- |\n| `--json` | Prints JSON |\n\n"
            "See [Lanes](lanes.md) and [Lanes: Rule keys](lanes.md#rule-keys).\n"
            "<!-- /commands -->",
        )

    def test_a_page_a_command_names_must_exist_with_its_heading(self):
        for path in ("reference/nosuch.md", "reference/lanes.md#nosuch"):
            table = {"groups": [{"title": "Run", "commands": [{
                "verb": "x", "summary": "", "usage": [], "about": [], "flags": [], "see": [path],
            }]}]}
            with self.subTest(path=path), self.assertRaises(ValueError):
                reference.commands(table, "docs/reference/cli.md", "each")


if __name__ == "__main__":
    unittest.main()
