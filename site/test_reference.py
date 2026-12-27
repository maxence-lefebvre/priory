"""The key tables of the reference pages hold what their schemas give."""

import json
import unittest

import reference


class KeyTables(unittest.TestCase):
    def test_each_page_holds_the_tables_its_schema_gives(self):
        for page, schemas in reference.PAGES.items():
            with self.subTest(page=page):
                text = (reference.ROOT / page).read_text(encoding="utf-8")
                self.assertEqual(
                    reference.fill(text, reference.load(schemas)), text,
                    f"{page} differs from its schema: run `python3 site/reference.py`",
                )

    def test_a_block_can_name_another_schema_of_its_page(self):
        schemas = {
            "factory": {"properties": {"name": {"type": "string"}}},
            "cases": {"definitions": {"Case": {"properties": {"label": {"$ref": "#/definitions/Class"}}},
                                      "Class": {"enum": ["trivial", "persons-call"]}}},
        }
        page = "<!-- keys: top -->\n<!-- /keys -->\n<!-- keys: cases:Case -->\n<!-- /keys -->"
        self.assertEqual(
            reference.fill(page, schemas),
            "<!-- keys: top -->\n"
            "| Key | Type | Required | Meaning |\n"
            "| --- | ---- | -------- | ------- |\n"
            "| `name` | string | no |  |\n"
            "<!-- /keys -->\n"
            "<!-- keys: cases:Case -->\n"
            "| Key | Type | Required | Meaning |\n"
            "| --- | ---- | -------- | ------- |\n"
            "| `label` | `trivial` or `persons-call` | no |  |\n"
            "<!-- /keys -->",
        )

    def test_a_type_names_the_values_of_an_enum_and_each_shape_of_a_union(self):
        definitions = {
            "Fair": {"enum": ["lane", "trigger"]},
            "Terminal": {"oneOf": [{"const": "watch"}, {"const": "off"}, {"const": "type"}]},
            "Ceiling": {"oneOf": [{"type": "number", "minimum": 1, "maximum": 100}, {"type": "object"}]},
            "Recipe": {"type": "object", "properties": {}},
        }
        kinds = {
            "fair": {"anyOf": [{"$ref": "#/definitions/Fair"}, {"type": "null"}]},
            "terminal": {"allOf": [{"$ref": "#/definitions/Terminal"}]},
            "ceiling": {"$ref": "#/definitions/Ceiling"},
            "setup": {"anyOf": [{"$ref": "#/definitions/Recipe"}, {"type": "null"}]},
            "plan_requires": {"type": "array", "items": {"$ref": "#/definitions/Fair"}},
        }
        self.assertEqual(
            {key: reference.kind(node, definitions) for key, node in kinds.items()},
            {
                "fair": "`lane` or `trigger`",
                "terminal": "`watch`, `off` or `type`",
                "ceiling": "number, 1 to 100 or table",
                "setup": "table",
                "plan_requires": "array of `lane` or `trigger` values",
            },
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
            "definitions": {"Rule": {"type": "object", "properties": {}}},
        }
        self.assertEqual(
            reference.fill("<!-- keys: top -->\nold\n<!-- /keys -->", {"lanes": schema}),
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
