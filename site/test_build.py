import re
import shutil
import tempfile
import unittest
from pathlib import Path

import build

PAGES = {p for _, ps in build.chapters() for p in ps}


class RewriteTarget(unittest.TestCase):
    def check(self, target, source, expected):
        self.assertEqual(build.rewrite_target(target, source, PAGES), expected)

    def test_keeps_a_link_between_pages_of_the_book(self):
        self.check("../reference/events.md#envelope", "docs/intake/envelope.md", "../reference/events.md#envelope")

    def test_points_a_link_to_a_folder_at_its_readme(self):
        self.check("docs/reference/", "README.md", "docs/reference/README.md")

    def test_points_the_root_readme_at_the_home_page(self):
        self.check("../README.md", "docs/prd.md", "../index.md")

    def test_keeps_a_copied_file_under_docs(self):
        self.check("docs/images/web-view-ask-390-light.png", "README.md", "docs/images/web-view-ask-390-light.png")

    def test_points_a_file_outside_the_book_at_github(self):
        self.check("DESIGN.md#copy", "README.md", f"{build.REPO}/blob/main/DESIGN.md#copy")
        self.check("../../examples/", "docs/reference/README.md", f"{build.REPO}/tree/main/examples")

    def test_leaves_urls_and_anchors_alone(self):
        self.check("https://lucide.dev", "DESIGN.md", "https://lucide.dev")
        self.check("#log", "docs/reference/factory.md", "#log")

    def test_keeps_a_query_apart_from_the_path(self):
        self.check("GETTING_STARTED.md?mode=print#concepts", "README.md", "GETTING_STARTED.md?mode=print#concepts")

    def test_skips_code(self):
        text = "\n".join([
            "[a](DESIGN.md) and `[b](DESIGN.md)` and [`e`](DESIGN.md)",
            "````md",
            "```",
            "[c](DESIGN.md)",
            "```",
            "````",
            "    [d](DESIGN.md)",
        ])
        out = build.rewrite_links(text, "README.md", PAGES).split("\n")
        design = f"{build.REPO}/blob/main/DESIGN.md"
        self.assertEqual(out[0], f"[a]({design}) and `[b](DESIGN.md)` and [`e`]({design})")
        self.assertEqual(out[3], "[c](DESIGN.md)")
        self.assertEqual(out[6], "    [d](DESIGN.md)")

    def rewrite(self, *lines):
        return build.rewrite_links("\n".join(lines), "docs/design/note.md", PAGES).split("\n")

    def test_rewrites_a_link_on_a_list_items_continuation_line(self):
        out = self.rewrite(
            "1. Keep the focus ring",
            "    ([DESIGN.md](../../DESIGN.md#accessibility)).",
        )
        self.assertEqual(out[1], f"    ([DESIGN.md]({build.REPO}/blob/main/DESIGN.md#accessibility)).")

    def test_rewrites_a_link_on_a_paragraphs_continuation_line(self):
        out = self.rewrite("A paragraph goes on", "    [here](../../DESIGN.md).")
        self.assertEqual(out[1], f"    [here]({build.REPO}/blob/main/DESIGN.md).")

    def test_keeps_an_indented_code_block(self):
        out = self.rewrite("A paragraph.", "", "    [code](../../DESIGN.md)", "    [more](../../DESIGN.md)")
        self.assertEqual(out[2:], ["    [code](../../DESIGN.md)", "    [more](../../DESIGN.md)"])

    def test_keeps_an_indented_code_block_inside_a_list_item(self):
        out = self.rewrite(
            "1. An item",
            "",
            "    [text](../../DESIGN.md)",
            "",
            "        [code](../../DESIGN.md)",
        )
        self.assertEqual(out[2], f"    [text]({build.REPO}/blob/main/DESIGN.md)")
        self.assertEqual(out[4], "        [code](../../DESIGN.md)")

    def test_keeps_a_fenced_block_indented_under_a_list_item(self):
        out = self.rewrite("1. An item", "", "    ```md", "    [code](../../DESIGN.md)", "    ```")
        self.assertEqual(out[3], "    [code](../../DESIGN.md)")


class Staging(unittest.TestCase):
    def test_refuses_a_symlinked_build_folder(self):
        build_dir = build.SITE / "build"
        if build_dir.exists() or build_dir.is_symlink():
            self.skipTest("site/build exists; this test needs a clean checkout")
        target = Path(tempfile.mkdtemp())
        build_dir.symlink_to(target)
        try:
            with self.assertRaises(SystemExit):
                build.main()
            self.assertEqual(list(target.iterdir()), [])
        finally:
            build_dir.unlink()
            target.rmdir()


class Tokens(unittest.TestCase):
    def test_the_site_links_the_shared_token_files_and_copies_no_color(self):
        page = (build.SITE / "theme" / "index.hbs").read_text(encoding="utf-8")
        for name in ("structure.css", "themes.css"):
            self.assertIn(f'href="{{{{ path_to_root }}}}assets/tokens/{name}"', page)
            self.assertTrue((build.ROOT / "design" / "tokens" / name).exists())
        css = (build.SITE / "theme" / "site.css").read_text(encoding="utf-8")
        self.assertNotRegex(css, r"#[0-9A-Fa-f]{3,8}\b|light-dark\(|rgba?\(")


class Tabs(unittest.TestCase):
    def test_the_top_bar_has_one_tab_per_diataxis_type_in_groups_order(self):
        tabs = build.tabs(build.chapters())
        self.assertEqual([t for t, _, _ in tabs], ["Tutorial", "How-to guides", "Reference", "Explanation"])
        self.assertEqual([first for _, first, _ in tabs], [
            "GETTING_STARTED.md",
            "docs/starting-from-a-starter.md",
            "docs/reference/README.md",
            "docs/concepts.md",
        ])
        grouped = [g for _, _, gs in tabs for g in gs]
        self.assertEqual(grouped, [title for title, _, _ in build.GROUPS])

    def test_the_staged_theme_links_each_tab_to_its_first_page(self):
        page = build.theme_page(build.tabs(build.chapters()))
        self.assertNotIn("<!-- tabs -->", page)
        self.assertIn('<nav class="tabs" aria-label="Sections">', page)
        self.assertIn('<a href="{{ path_to_root }}GETTING_STARTED.html" data-groups="Tutorial">Tutorial</a>', page)
        self.assertIn('<a href="{{ path_to_root }}docs/concepts.html" data-groups="How it works|The intake', page)


class CopyAsMarkdown(unittest.TestCase):
    def test_build_stages_each_page_source_beside_it_as_text(self):
        out = Path(tempfile.mkdtemp())
        try:
            build.stage_markdown(out, {"docs/concepts.md"})
            self.assertEqual(
                (out / "docs/concepts.md.txt").read_text(encoding="utf-8"),
                (build.ROOT / "docs/concepts.md").read_text(encoding="utf-8"),
            )
        finally:
            shutil.rmtree(out)

    def test_each_page_has_a_copy_as_markdown_button_for_its_source(self):
        page = (build.SITE / "theme" / "index.hbs").read_text(encoding="utf-8")
        self.assertIn('data-markdown="{{ path_to_root }}{{ path }}.txt"', page)
        self.assertIn("Copy as Markdown", page)


class OnThisPage(unittest.TestCase):
    def test_the_current_heading_takes_the_amber_rule(self):
        css = (build.SITE / "theme" / "site.css").read_text(encoding="utf-8")
        rule = re.search(r'\.toc a\[aria-current="true"\] \{([^}]*)\}', css)
        self.assertIn("border-left: 2px solid var(--wait)", rule[1])


class Chapters(unittest.TestCase):
    def test_every_doc_page_is_listed_once(self):
        listed = [p for _, ps in build.chapters() for p in ps]
        self.assertEqual(len(listed), len(set(listed)))
        docs = build.ROOT / "docs"
        on_disk = {p.relative_to(build.ROOT).as_posix() for p in docs.glob("*/*.md")} | {
            p.relative_to(build.ROOT).as_posix() for p in docs.glob("*.md")
        }
        self.assertEqual(on_disk - set(listed), set())

    def test_the_adapters_group_lists_herdr_then_github_then_the_claude_plugin(self):
        adapters = dict(build.chapters())["Adapters"]
        self.assertEqual(
            adapters,
            [
                "docs/adapters/herdr.md",
                "docs/adapters/github.md",
                "docs/adapters/claude-plugin.md",
            ],
        )

    def test_the_split_pages_sit_in_their_diataxis_groups(self):
        groups = dict(build.chapters())
        self.assertIn("docs/installing-the-herdr-adapter.md", groups["How-to guides"])
        self.assertIn("docs/reference/herdr-panels.md", groups["Reference"])
        self.assertIn("docs/reference/tools.md", groups["Reference"])
        self.assertIn("docs/daemon/tools.md", groups["How it works"])

    def test_home_includes_every_section_it_names(self):
        home = build.home(PAGES)
        self.assertNotIn("<!-- include", home)
        self.assertIn("docs/concepts.md", home)

    def test_home_and_readme_give_the_install_script_and_nix_first(self):
        script = "curl -fsSL https://raw.githubusercontent.com/maxence-lefebvre/priory/main/install.sh | sh"
        nix = "nix profile install github:maxence-lefebvre/priory"
        for text in (build.home(PAGES), (build.ROOT / "README.md").read_text(encoding="utf-8")):
            self.assertIn(script, text)
            self.assertIn(nix, text)
            cargo = text.index("cargo install --path crates/priory")
            self.assertLess(text.index(script), cargo)
            self.assertLess(text.index(nix), cargo)


if __name__ == "__main__":
    unittest.main()


class Intro(unittest.TestCase):
    def test_the_home_intro_leaves_out_the_readme_tagline(self):
        intro = build.section("README.md", "intro")
        self.assertNotIn("<!-- tagline", intro)
        self.assertNotIn("Build your own agent factory", intro)
        self.assertTrue(intro.startswith("Priory runs coding agents"), intro[:80])
