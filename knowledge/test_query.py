import copy
import json
from pathlib import Path
import tempfile
import unittest

import query


class RetrievalTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.chunks = query.load_corpus()
        cls.index = json.loads(query.safe_read(query.ROOT, query.INDEX_PATH))

    def test_complete_allowlist_and_bounded_source_chunks(self):
        self.assertEqual({c.path for c in self.chunks}, query.ALLOWED_DOCS)
        self.assertEqual(len(query.validate_index(self.index)), 8)
        for chunk in self.chunks:
            self.assertTrue(chunk.heading)
            self.assertLessEqual(len(chunk.excerpt), query.MAX_CHUNK_CHARS)
            self.assertIn(chunk.excerpt, query.safe_read(query.ROOT, chunk.path))

    def test_growth_retrieves_actual_rule_excerpt(self):
        results = query.search(self.chunks, "growth thresholds unfolding care", 3)
        self.assertTrue(any(hit["path"] in ("specs/core.md", "specs/product.md")
                            and "growth" in hit["heading"].lower()
                            and ("unfold" in hit["excerpt"].lower() or "qualifying" in hit["excerpt"].lower())
                            for hit in results), results)
        self.assertEqual(results, query.search(self.chunks, "growth thresholds unfolding care", 3))

    def test_drag_retrieves_linux_context(self):
        results = query.search(self.chunks, "drag menu wayland", 3)
        self.assertTrue(any(hit["path"] == "crates/linux/CONTEXT.md" and "drag" in hit["excerpt"].lower()
                            and hit["heading"] == "Linux adapter" for hit in results), results)

    def test_assets_retrieves_actual_assets_contract(self):
        results = query.search(self.chunks, "assets sprite manifest health clips", 3)
        self.assertTrue(any(hit["path"] == "docs/assets.md" and "assets" in hit["excerpt"].lower()
                            for hit in results), results)

    def test_single_keyword_handoffs(self):
        expected = {"growth": {"specs/product.md", "specs/core.md"}, "drag": {"crates/linux/CONTEXT.md"}, "assets": {"docs/assets.md"}}
        for keyword, path in expected.items():
            with self.subTest(keyword=keyword):
                results = query.search(self.chunks, keyword, 3)
                self.assertIn(results[0]["path"], path)
                self.assertTrue(results[0]["heading"])
                self.assertIn(keyword, results[0]["excerpt"].lower())

    def test_no_match_and_bounds(self):
        self.assertEqual(query.search(self.chunks, "xylophonefromthemoon", 3), [])
        with self.assertRaises(ValueError):
            query.search(self.chunks, "a" * 513)
        with self.assertRaises(ValueError):
            query.search(self.chunks, "grow", 13)

    def test_index_rejects_missing_duplicate_and_traversal(self):
        mutations = []
        missing = copy.deepcopy(self.index); missing["documents"].pop(); mutations.append(missing)
        duplicate = copy.deepcopy(self.index); duplicate["documents"][1] = duplicate["documents"][0]; mutations.append(duplicate)
        traversal = copy.deepcopy(self.index); traversal["documents"][0]["path"] = "../private.md"; mutations.append(traversal)
        private = copy.deepcopy(self.index); private["documents"][0]["path"] = "state.json"; mutations.append(private)
        for mutation in mutations:
            with self.assertRaises(query.CorpusError):
                query.validate_index(mutation)
        with self.assertRaises(query.CorpusError):
            query.safe_read(query.ROOT, "../private.md")

    def test_symlink_and_oversize_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / "outside.txt"
            target.write_text("synthetic secret", encoding="utf-8")
            path = root / "AGENTS.md"
            path.symlink_to(target)
            with self.assertRaises(query.CorpusError):
                query.safe_read(root, "AGENTS.md")
            path.unlink()
            path.write_bytes(b"x" * (query.MAX_DOC_BYTES + 1))
            with self.assertRaises(query.CorpusError):
                query.safe_read(root, "AGENTS.md")
            (root / "specs").symlink_to(root)
            with self.assertRaises(query.CorpusError):
                query.safe_read(root, "specs/core.md")

    def test_heading_ignores_code_fence(self):
        chunks = query.markdown_chunks("AGENTS.md", "# Title\n\n```sh\n# example\n```\n\n## Actual\nBody", ())
        self.assertEqual([c.heading for c in chunks], ["Title", "Title / Actual"])
        self.assertIn("# example", chunks[0].excerpt)


if __name__ == "__main__":
    unittest.main()
