"""Check preview cache identities, budget and invalidation."""
import importlib.util
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from hashlib import sha256

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/preview_cache.py"
SPEC = importlib.util.spec_from_file_location("morpheus_preview_cache", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class CacheTests(unittest.TestCase):
    def test_exact_source_identity_immutable_revision_and_lru(self):
        audio = b"test source"
        document = {
            "source": {"sha256": sha256(audio).hexdigest()},
            "render_operator": "test",
            "head": 1,
            "revisions": [{"sha256": "first"}, {"sha256": "second"}],
        }
        num_renders = 0

        def render():
            nonlocal num_renders
            num_renders += 1
            return {"audio": "YXVkaW8=", "pixels": "cGl4ZWxz"}

        with TemporaryDirectory() as directory:
            binary = Path(directory) / "executable"
            binary.write_bytes(b"build")
            cache = MODULE.PreviewCache(5000)

            def preview(source=audio):
                return cache.preview(binary, json.dumps(document), source, render)

            expected, state = preview()
            assert state == "miss"
            document["generation"] = 2
            assert preview() == (expected, "hit")
            assert num_renders == 1
            with self.assertRaisesRegex(ValueError, "Source digest mismatch"):
                preview(b"test SOURCe")
            assert num_renders == 1
            binary.write_bytes(b"new build")
            assert preview()[1] == "miss"
            document["head"] = 2
            assert preview()[1] == "miss"
            document["head"] = 1
            assert preview()[1] == "miss"
            assert len(cache.entries) == 1
            assert cache.bytes <= cache.limit

    def test_large_entry_and_disabled_cache(self):
        audio = b"test source"
        document = json.dumps({
            "source": {"sha256": sha256(audio).hexdigest()},
            "render_operator": "test",
            "head": 1,
            "revisions": [{"sha256": "first"}],
        })

        def render():
            return {"audio": "a" * 30_000, "pixels": "b" * 12_000}

        cache = MODULE.PreviewCache(5000)
        for _ in range(2):
            assert cache.preview(SCRIPT, document, audio, render)[1] == "miss"
            assert cache.bytes == 0
        assert MODULE.PreviewCache(0).preview(SCRIPT, document, audio, render)[1] == "disabled"


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1], verbosity=2)
