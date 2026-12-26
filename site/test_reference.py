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


if __name__ == "__main__":
    unittest.main()
