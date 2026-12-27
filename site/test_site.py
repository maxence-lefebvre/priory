"""Build the whole site with mdBook and check what a reader gets: old addresses, sidebar, search."""

import json
import os
import posixpath
import re
import shutil
import subprocess
import unittest
from contextlib import redirect_stdout
from io import StringIO

import build

HTML = build.SITE / "build" / "html"
REFRESH = re.compile(r'<meta http-equiv="refresh" content="0; URL=([^"]+)">')


def page(address):
    return (HTML / address).read_text(encoding="utf-8")


class BuiltSite(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        mdbook = shutil.which("mdbook")
        if not mdbook:
            if os.environ.get("CI"):
                raise RuntimeError("mdbook is not on PATH")
            raise unittest.SkipTest("mdbook is not on PATH")
        cls.fresh = not (build.SITE / "build").exists()
        with redirect_stdout(StringIO()):
            build.main()
        subprocess.run([mdbook, "build", str(build.SITE / "build")], check=True, capture_output=True)

    @classmethod
    def tearDownClass(cls):
        if getattr(cls, "fresh", False):
            shutil.rmtree(build.SITE / "build")

    def test_every_address_the_live_site_answered_leads_to_a_page_and_keeps_its_fragment(self):
        lines = (build.SITE / "live-addresses.txt").read_text(encoding="utf-8").splitlines()
        addresses = [line for line in lines if line and not line.startswith("#")]
        self.assertEqual(len(addresses), 176)
        for old in addresses:
            with self.subTest(old=old):
                text = page(old)
                target = REFRESH.search(text)
                if not target:
                    self.assertEqual(old, "index.html")
                    continue
                self.assertIn("url.hash = window.location.hash", text)
                path, _, fragment = target[1].partition("#")
                new = posixpath.normpath(posixpath.join(posixpath.dirname(old), path))
                self.assertIsNone(REFRESH.search(page(new)), f"{old} redirects to a redirect")
                if fragment:
                    self.assertIn(f'id="{fragment}"', page(new))

    def test_the_sidebar_opens_the_current_group_and_marks_the_page_with_no_script(self):
        nav = re.search(r'<nav id="mdbook-sidebar".*?</nav>\n', page("concepts/waits.html"), re.S)[0]
        self.assertNotIn("<script", nav)
        self.assertIn('<p class="section">Concepts</p>', nav)
        self.assertNotIn(">Factory files<", nav)
        opened = re.findall(r"<details open><summary>([^<]+)<", nav)
        self.assertEqual(opened, ["Asking and waiting"])
        self.assertIn('<a href="../concepts/waits.html" aria-current="page">', nav)

    def test_project_pages_and_the_landing_are_left_out_of_the_search_index(self):
        index = next(HTML.glob("searchindex*.js")).read_text(encoding="utf-8")
        urls = json.loads(re.search(r'"doc_urls":(\[.*?\])', index)[1])
        self.assertTrue(any(u.startswith("concepts/waits.html") for u in urls))
        self.assertFalse([u for u in urls if u.startswith("project/")])
        self.assertFalse([u for u in urls if u.startswith("index.html")])
        self.assertTrue((HTML / "project" / "requirements.html").exists())

    def test_on_this_page_links_each_heading_by_the_id_mdbook_gave_it(self):
        checked = 0
        for p in build.pages():
            text = page(build.html_of(p.staged))
            aside = re.search(r'<aside class="toc".*?</aside>', text, re.S)
            if not aside:
                continue
            ids = set(re.findall(r'<h[2-3] id="([^"]+)"', text))
            links = re.findall(r'href="#([^"]+)"', aside[0])
            with self.subTest(page=p.path):
                self.assertEqual([a for a in links if a not in ids], [])
            checked += 1
        self.assertGreater(checked, 150)

    def test_every_page_is_slate_and_loads_the_code_colours_and_the_print_sheet(self):
        css = (build.SITE / "theme" / "site.css").read_text(encoding="utf-8")
        self.assertIn("@media print", css)
        for address in ("index.html", "start/first-task.html", "reference/cli.html", "404.html"):
            with self.subTest(address=address):
                text = page(address)
                self.assertIn('<html lang="en" data-theme="slate"', text)
                script = re.search(r'<script src="([^"]*highlight[^"]*\.js)"', text)[1]
                self.assertTrue((HTML / posixpath.normpath(posixpath.join(posixpath.dirname(address), script))).exists() or (HTML / script).exists())

    def test_the_landing_links_only_pages_and_pictures_that_exist(self):
        home = re.search(r'<div class="home">.*</div>', page("index.html"), re.S)[0]
        links = re.findall(r'href="([^"#:]+\.html)', home)
        self.assertGreater(len(links), 15)
        self.assertEqual([link for link in links if not (HTML / link).exists()], [])
        desk = re.findall(r'<img class="shot mode-(light|dark)" src="([^"]+)"', home)
        self.assertEqual([mode for mode, _ in desk], ["light", "dark"])
        self.assertEqual([src for _, src in desk if not (HTML / src).exists()], [])

    def test_the_not_found_page_has_no_crumbs_or_copy_button(self):
        text = page("404.html")
        self.assertNotIn('class="crumbs"', text)
        self.assertNotIn("Copy as Markdown", text)

    def test_a_chart_page_keeps_its_source_and_ships_the_chart_code_beside_it(self):
        text = page("reference/lanes.html")
        self.assertIn('<code class="language-mermaid">flowchart TD', text)
        self.assertIn("In words:", text)
        for name in ("chart.js", "LICENSES.txt"):
            self.assertEqual((HTML / "assets" / name).read_bytes(), (build.WEB_DIST / name).read_bytes())

    def test_the_not_found_page_sends_the_reader_to_each_section(self):
        text = page("404.html")
        self.assertIn('<base href="/priory/">', text)
        for address in ("start/first-task.html", "guides/using-the-web-view.html", "reference/index.html", "concepts/index.html"):
            self.assertIn(f'href="{address}"', text)

    def test_every_page_has_the_bottom_bar_and_marks_its_own_section(self):
        tabs = set(build.TABS)
        for p in build.pages():
            with self.subTest(page=p.staged):
                bar = re.search(r'<nav class="tabbar" aria-label="Sections">(.*?)</nav>', page(build.html_of(p.staged)))[1]
                self.assertEqual(len(re.findall(r"<a ", bar)), 4)
                current = re.findall(r'aria-current="true"><svg[^>]*>.*?</svg>(\w+)</a>', bar)
                self.assertEqual(current, [p.section] if p.section in tabs else [])
        for address in ("index.html", "404.html"):
            with self.subTest(page=address):
                bar = re.search(r'<nav class="tabbar" aria-label="Sections">(.*?)</nav>', page(address))[1]
                self.assertEqual(len(re.findall(r"<a ", bar)), 4)
                self.assertNotIn("aria-current", bar)

    def test_a_search_for_a_pages_subject_gives_that_page_first(self):
        # elasticlunr ranks with the weights book.toml gives, as searcher.js does in the browser.
        script = (
            "const fs = require('fs'), vm = require('vm'), dir = process.argv[1];"
            "const file = (re) => dir + '/' + fs.readdirSync(dir).find((f) => re.test(f));"
            "const ctx = { window: { search: {} } }; vm.createContext(ctx);"
            "vm.runInContext(fs.readFileSync(file(/^elasticlunr.*\\.js$/), 'utf8') + ';window.elasticlunr = elasticlunr;', ctx);"
            "vm.runInContext(fs.readFileSync(file(/^searchindex.*\\.js$/), 'utf8'), ctx);"
            "const s = ctx.window.search, index = ctx.window.elasticlunr.Index.load(s.index);"
            "const first = (q) => s.doc_urls[index.search(q, s.search_options)[0].ref].split('#')[0];"
            "console.log(JSON.stringify(JSON.parse(process.argv[2]).map(first)));"
        )
        expected = {
            "spend cap": "concepts/spend.html",
            "lanes": "reference/lanes.html",
            "waits": "concepts/waits.html",
            "install": "start/install.html",
            "triggers": "reference/triggers.html",
            "run your first task": "start/first-task.html",
        }
        out = subprocess.run([need_node(), "-e", script, str(HTML), json.dumps(list(expected))], check=True, capture_output=True, text=True)
        self.assertEqual(dict(zip(expected, json.loads(out.stdout))), expected)


def need_node():
    node = shutil.which("node")
    if not node:
        if os.environ.get("CI"):
            raise RuntimeError("node is not on PATH")
        raise unittest.SkipTest("node is not on PATH")
    return node


class SearchGroups(unittest.TestCase):
    """site/theme/search.js sorts search results into the bottom bar's sections."""

    def groups(self, addresses, ranked=False):
        script = (
            "const { searchGroups, byBestResult } = require(process.argv[1]);"
            "const sections = [['Start', 'start'], ['Guides', 'guides'], ['Reference', 'reference'], ['Concepts', 'concepts']];"
            "const groups = searchGroups(JSON.parse(process.argv[2]), sections);"
            f"console.log(JSON.stringify({'byBestResult(groups)' if ranked else 'groups'}));"
        )
        search = str(build.SITE / "theme" / "search.js")
        out = subprocess.run([need_node(), "-e", script, search, json.dumps(addresses)], check=True, capture_output=True, text=True)
        return [(g["name"], g["items"]) for g in json.loads(out.stdout)]

    def test_the_chips_groups_follow_the_sections_order_and_keep_each_groups_rank_order(self):
        addresses = ["concepts/waits.html#holds", "reference/factory.html#caps", "guides/journals.html", "concepts/spend-caps.html"]
        self.assertEqual(self.groups(addresses), [("Start", []), ("Guides", [2]), ("Reference", [1]), ("Concepts", [0, 3])])

    def test_the_list_opens_with_the_group_of_the_best_result_and_leaves_out_empty_groups(self):
        addresses = ["concepts/waits.html#holds", "reference/factory.html#caps", "guides/journals.html", "concepts/spend-caps.html"]
        self.assertEqual(self.groups(addresses, ranked=True), [("Concepts", [0, 3]), ("Reference", [1]), ("Guides", [2])])

    def test_the_landing_page_counts_as_start(self):
        self.assertEqual(self.groups(["index.html#what-is-different", "start/install.html?highlight=x#before"])[0], ("Start", [0, 1]))

    def test_a_result_outside_every_section_comes_last_under_other(self):
        self.assertEqual(self.groups(["project/index.html", "reference/cli.html"])[-2:], [("Concepts", []), ("Other", [0])])


if __name__ == "__main__":
    unittest.main()
