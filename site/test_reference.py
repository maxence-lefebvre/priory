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


if __name__ == "__main__":
    unittest.main()
