import re
import shutil
import tempfile
import unittest
from pathlib import Path

import build

PAGES = build.pages()
WHERE = build.addresses(PAGES)


class RewriteTarget(unittest.TestCase):
    def check(self, target, source, expected):
        self.assertEqual(build.rewrite_target(target, source, WHERE), expected)

    def test_points_a_link_between_pages_at_the_new_address_of_each(self):
        self.check("../reference/events.md#envelope", "docs/intake/envelope.md", "../reference/events.md#envelope")
        self.check("../daemon/waits.md#waits", "docs/intake/slack.md", "../../concepts/waits.md#waits")
        self.check("docs/daemon/room.md#agents-slice", "GETTING_STARTED.md", "../concepts/room.md#agents-slice")

    def test_points_a_link_to_a_folder_at_its_readme(self):
        self.check("docs/reference/", "README.md", "reference/index.md")

    def test_points_the_root_readme_at_the_home_page(self):
        self.check("../README.md", "docs/prd.md", "../index.md")

    def test_keeps_a_copied_file_under_docs(self):
        self.check("docs/images/web-view-ask-390-light.png", "README.md", "docs/images/web-view-ask-390-light.png")
        self.check("../images/diagrams/runners.svg", "docs/daemon/runners.md", "../docs/images/diagrams/runners.svg")

    def test_points_a_file_outside_the_book_at_github(self):
        self.check("DESIGN.md#copy", "README.md", f"{build.REPO}/blob/main/DESIGN.md#copy")
        self.check("../../examples/", "docs/reference/README.md", f"{build.REPO}/tree/main/examples")

    def test_leaves_urls_and_anchors_alone(self):
        self.check("https://lucide.dev", "DESIGN.md", "https://lucide.dev")
        self.check("#log", "docs/reference/factory.md", "#log")

    def test_keeps_a_query_apart_from_the_path(self):
        self.check("GETTING_STARTED.md?mode=print#concepts", "README.md", "start/first-task.md?mode=print#concepts")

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
        out = build.rewrite_links(text, "README.md", WHERE).split("\n")
        design = f"{build.REPO}/blob/main/DESIGN.md"
        self.assertEqual(out[0], f"[a]({design}) and `[b](DESIGN.md)` and [`e`]({design})")
        self.assertEqual(out[3], "[c](DESIGN.md)")
        self.assertEqual(out[6], "    [d](DESIGN.md)")

    def test_a_link_whose_text_is_a_file_name_shows_the_pages_title(self):
        text = "See [watches.md](watches.md), [`routing.md`](../daemon/routing.md#claims) and [DESIGN.md](../../DESIGN.md)."
        self.assertEqual(build.rewrite_links(text, "docs/intake/linear.md", WHERE), (
            "See [Watches](../../concepts/intake-watches.md), [Messages and routing](../../concepts/routing.md#claims)"
            f" and [DESIGN.md]({build.REPO}/blob/main/DESIGN.md)."
        ))

    def test_rewrites_a_link_whose_text_wraps_or_holds_brackets(self):
        out = build.rewrite_links(
            "See [agents\nslice](daemon/room.md#agents-slice) and [`[log]`](reference/factory.md#log).",
            "docs/running-as-services.md",
            WHERE,
        ).split("\n")
        self.assertEqual(out, ["See [agents", "slice](../concepts/room.md#agents-slice) and [`[log]`](../reference/factory.md#log)."])

    def test_rewrites_a_link_after_a_code_span_that_wraps(self):
        out = build.rewrite_links("Text `a code\nspan`, [plan](../daemon/tools.md#plan)", "docs/reference/tools.md", WHERE)
        self.assertTrue(out.endswith("[plan](../concepts/tools.md#plan)"), out)

    def rewrite(self, *lines):
        return build.rewrite_links("\n".join(lines), "docs/design/README.md", WHERE).split("\n")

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
    def test_the_top_bar_has_one_tab_per_section_and_marks_the_current_one_with_no_script(self):
        page = build.theme_page(PAGES, {})
        tabs = re.search(r'<nav class="tabs" aria-label="Sections">(.*?)</nav>', page)[1]
        self.assertEqual(re.findall(r">(\w+)</a>", tabs), ["Start", "Guides", "Reference", "Concepts"])
        self.assertIn('<a href="{{ path_to_root }}start/first-task.html"{{#if (or (eq path "start/install.md")', tabs)
        self.assertNotIn("<!--", page)

    def test_the_bottom_bar_has_one_link_per_section_with_its_folder_and_marks_the_current_one(self):
        page = build.theme_page(PAGES, {})
        bar = re.search(r'<nav class="tabbar" aria-label="Sections">(.*?)</nav>', page)[1]
        self.assertEqual(re.findall(r'data-folder="(\w+)"', bar), ["start", "guides", "reference", "concepts"])
        self.assertEqual(re.findall(r"</svg>(\w+)</a>", bar), ["Start", "Guides", "Reference", "Concepts"])
        self.assertEqual(bar.count('aria-current="true"'), 4)

    def test_search_says_which_section_it_leaves_out_and_links_it(self):
        page = build.theme_page(PAGES, {})
        foot = re.search(r'<p class="results-foot">(.*?)</p>', page)[1]
        self.assertEqual(re.sub(r"<[^>]+>", "", foot), "Search leaves out the requirements, decisions and design notes. The footer links them too.")
        self.assertIn('<a href="{{ path_to_root }}project/requirements.html">requirements</a>', foot)


class Turns(unittest.TestCase):
    def test_a_labelled_paragraph_and_what_follows_it_become_one_turn_with_its_mark(self):
        text = "\n".join([
            "## 2. Run it",
            "",
            "Intro, in no turn.",
            "",
            "**Your turn, once.** Run this:",
            "",
            "```sh",
            "**Priory answers.** inside code is no label",
            "```",
            "",
            "**Priory answers.** It prints a line.",
            "",
            "**The agent's turn.** It works.",
            "",
            "A note that stays in the agent's turn.",
            "",
            "## 3. Next",
            "",
            "Not **Done.** in the middle of a line.",
        ])
        staged = build.turns(text)
        kinds = re.findall(r'<div class="turn (\w+)"><svg class="mk \1"', staged)
        self.assertEqual(kinds, ["you", "world", "agent"])
        agent = staged.split('<div class="turn agent">')[1].split("</div>")[0]
        self.assertIn("A note that stays", agent)
        self.assertEqual(staged.count('<div class="turn'), staged.count("</div>"))
        self.assertIn("**Priory answers.** inside code is no label\n```", staged)
        self.assertIn("\n\n</div>\n\n## 3. Next", staged)
        self.assertNotIn("Intro", staged.split('<div class="turn')[1])

    def test_the_label_stays_in_the_text_so_the_page_reads_with_no_style(self):
        staged = build.turns("**Done.** The pull request is open.")
        self.assertIn('<svg class="mk done" viewBox="0 0 16 16" aria-hidden="true">', staged)
        self.assertIn("\n\n**Done.** The pull request is open.\n\n</div>", staged)

    def test_the_tutorial_draws_each_of_its_turns(self):
        page = (build.ROOT / "GETTING_STARTED.md").read_text(encoding="utf-8")
        labels = len(re.findall(r"^\*\*(Your turn|Priory answers|The agent's turn|Done)", page, re.M))
        self.assertGreater(labels, 10)
        self.assertEqual(build.turns(page).count('<div class="turn'), labels)


class CopyAsMarkdown(unittest.TestCase):
    def test_build_stages_each_page_source_beside_it_as_text(self):
        out = Path(tempfile.mkdtemp())
        try:
            build.stage_markdown(out, [p for p in PAGES if p.path == "docs/concepts.md"])
            self.assertEqual(
                (out / "concepts/index.md.txt").read_text(encoding="utf-8"),
                (build.ROOT / "docs/concepts.md").read_text(encoding="utf-8"),
            )
        finally:
            shutil.rmtree(out)

    def test_each_page_has_a_copy_as_markdown_button_for_its_source(self):
        page = (build.SITE / "theme" / "index.hbs").read_text(encoding="utf-8")
        self.assertIn('data-markdown="{{ path_to_root }}{{ path }}.txt"', page)
        self.assertIn("Copy as Markdown", page)


class OnThisPage(unittest.TestCase):
    def test_the_current_heading_takes_the_ink_rule_since_gold_is_the_persons_turn(self):
        css = (build.SITE / "theme" / "site.css").read_text(encoding="utf-8")
        rule = re.search(r'\.toc a\[aria-current="true"\] \{([^}]*)\}', css)
        self.assertIn("border-left: 2px solid var(--emph)", rule[1])


class Pages(unittest.TestCase):
    def test_every_doc_page_has_one_address(self):
        listed = [p.path for p in PAGES]
        self.assertEqual(len(listed), len(set(listed)))
        self.assertEqual(len({p.staged for p in PAGES}), len(PAGES))
        docs = build.ROOT / "docs"
        on_disk = {p.relative_to(build.ROOT).as_posix() for p in docs.glob("*/*.md")} | {
            p.relative_to(build.ROOT).as_posix() for p in docs.glob("*.md")
        }
        self.assertEqual(on_disk - set(listed), set())

    def test_each_page_sits_in_its_section_at_its_address(self):
        found = {p.path: (p.section, p.group, p.staged) for p in PAGES}
        self.assertEqual(found["GETTING_STARTED.md"], ("Start", "First steps", "start/first-task.md"))
        self.assertEqual(found["docs/adapters/github.md"], ("Guides", "Adapters", "guides/adapters/github.md"))
        self.assertEqual(found["docs/intake/linear.md"], ("Reference", "Sources and events", "reference/sources/linear.md"))
        self.assertEqual(found["docs/intake/envelope.md"], ("Concepts", "The intake", "concepts/intake-envelope.md"))
        self.assertEqual(found["docs/daemon/tools.md"], ("Concepts", "Tasks and runs", "concepts/tools.md"))
        self.assertEqual(found["docs/design/README.md"], ("Project", "Design notes", "project/design/index.md"))

    def test_a_page_the_table_does_not_name_joins_its_folders_group(self):
        self.assertEqual(
            [p.staged for p in PAGES if p.group == "Decisions"],
            [f"project/decisions/{p.stem}.md" for p in sorted((build.ROOT / "docs" / "adr").glob("*.md"))],
        )

    def test_each_old_address_redirects_to_the_new_one_relative_to_it(self):
        moves = build.redirects(PAGES)
        self.assertEqual(moves["/GETTING_STARTED.html"], "start/first-task.html")
        self.assertEqual(moves["/docs/daemon/waits.html"], "../../concepts/waits.html")
        self.assertEqual(moves["/docs/daemon/memory-gate.html"], "../../concepts/room.html#memory-gate")


class Headings(unittest.TestCase):
    def test_ids_follow_mdbook_and_repeat_with_a_count(self):
        text = "# Title\n\n## The `[log]` table & co!\n\n```\n## not a heading\n```\n\n## [Linked](x.md) *words*\n\n### Title\n"
        self.assertEqual(build.headings(text), [
            (1, "title", "Title"),
            (2, "the-log-table--co", "The [log] table & co!"),
            (2, "linked-words", "Linked words"),
            (3, "title-1", "Title"),
        ])

    def test_snake_case_in_a_heading_keeps_its_underscores(self):
        self.assertEqual(build.headings("## The run_id and `PRIORY_DB`")[0][1], "the-run_id-and-priory_db")


    def test_home_includes_every_section_it_names(self):
        home = build.home(WHERE)
        self.assertNotIn("<!-- include", home)
        self.assertIn("(concepts/spend.md)", home)

    def test_home_and_readme_give_the_install_script_and_nix_first(self):
        script = "curl -fsSL https://raw.githubusercontent.com/maxence-lefebvre/priory/main/install.sh | sh"
        nix = "nix profile install github:maxence-lefebvre/priory"
        for text in (build.home(WHERE), (build.ROOT / "README.md").read_text(encoding="utf-8")):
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
        self.assertNotIn("Run coding agents on machines you own", intro)
        self.assertTrue(intro.startswith("Priory is for a developer"), intro[:80])
