"""Check the loopback service, restricted routes and input handling with stdlib."""
import http.client
import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/morpheus").resolve()


class LocalService(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.process = subprocess.Popen(
            [sys.executable, str(ROOT / "scripts/studio.py"), "--binary", BIN, "--port", "0"],
            stdout=subprocess.PIPE, text=True,
            env={**os.environ, "MORPHEUS_PREVIEW_CACHE_BYTES": "33554432"})
        cls.addClassCleanup(cls.stop)
        cls.url = cls.process.stdout.readline().strip().rstrip("/")
        assert cls.url.startswith("http://127.0.0.1:")
        cls.host = cls.url.removeprefix("http://")

    @classmethod
    def stop(cls):
        cls.process.terminate()
        cls.process.wait(timeout=5)
        cls.process.stdout.close()

    def request(self, path, expected, method="GET", body=b"", **headers):
        conn = http.client.HTTPConnection(self.host, timeout=10)
        self.addCleanup(conn.close)
        conn.request(method, path, body, headers)
        response = conn.getresponse()
        data = response.read()
        self.assertEqual(response.status, expected, data[:100])
        self.assertIsNone(response.getheader("Access-Control-Allow-Origin"))
        self.assertEqual(response.getheader("Cache-Control"), "no-store")
        self.preview_cache = response.getheader("X-Morpheus-Preview-Cache")
        self.response_type = response.getheader("Content-Type")
        return data

    def test_scope(self):
        for path in ("/", "/style.css", "/app.js", "/recovery.js", "/fixture.wav"):
            self.request(path, 200)
        for path in ("/.git/config", "/../Cargo.toml", "/web/", "/process"):
            self.request(path, 404)
        self.request("/", 403, Host="other.invalid")
        self.request("/process", 403, "POST")
        self.request("/process", 403, "POST", Origin="https://other.invalid")
        self.request("/process", 413, "POST", Origin=self.url, **{"Content-Length":"99999999"})
        self.request("/process", 400, "POST", b"bad", Origin=self.url)

    def post(self, path, fields, expected, accept="application/json"):
        body = b"".join(
            b'--probe-boundary\r\nContent-Disposition: form-data; name="' + key
            + b'"; filename="../../outside.wav"\r\n\r\n' + item + b'\r\n'
            for key, item in fields)
        result = self.request(path, expected, "POST", body + b"--probe-boundary--",
                              Origin=self.url, Accept=accept,
                              **{"Content-Type": "multipart/form-data; boundary=probe-boundary"})
        return json.loads(result) if self.response_type == "application/json" else result

    def test_multipart(self):
        src = self.request("/fixture.wav", 200)
        audio = (b"audio", src)
        edits = (b"brushes", b"[]")
        self.assertEqual(len(self.post("/suggest/1", [audio, edits], 200)), 6)
        for parts in ([audio, audio], [edits, edits], [audio], [audio, (b"brushes", b"{}")],
                      [audio, (b"brushes", b"[[1,2,3,4,5]]")], [(b"audio", b"broken"), edits]):
            self.assertIn("error", self.post("/suggest/1", parts, 400))

    def test_project_gateway(self):
        src = self.request("/fixture.wav", 200)
        audio = (b"audio", src)
        label = (b"label", b"<source.wav>")
        result = self.post("/project/init", [audio, label], 200)
        document = json.loads(result["project"])
        self.assertEqual(document["source"]["display_name"], "<source.wav>")
        self.assertEqual(document["source"]["sha256"], hashlib.sha256(src).hexdigest())
        # Whitespace in uploaded project documents is preserved by the adapter.
        original = "\r\n  " + result["project"] + "\r\n"
        project = (b"project", original.encode())
        self.assertEqual(self.post("/project/inspect", [project], 200)["project"], original)
        self.assertEqual(self.post("/project/open", [project, audio], 200)["preview"]["revision"], 1)
        wrong = (b"audio", src[:-1] + bytes([src[-1] ^ 1]))
        self.assertIn("digest", self.post("/project/open", [project, wrong], 400)["error"].lower())
        relinked = self.post("/project/open", [project, audio, (b"label", b"moved.wav")], 200)
        self.assertEqual(json.loads(relinked["project"])["source"]["display_name"], "moved.wav")
        self.assertIn("error", self.post("/project/open", [project], 400))
        self.assertIn("error", self.post("/project/inspect", [project, project], 400))
        self.assertIn("error", self.post("/project/inspect", [(b"project", b'{"version":1}')], 400))
        self.assertIn("error", self.post("/project/inspect", [project, (b"path", b"../../Cargo.toml")], 400))
        self.assertIn("error", self.post("/project/inspect", [(b"project", b"x" * (8 * 1024 * 1024 + 1))], 400))
        bad = (b"command", b'{"op":"checkout","revision":999}')
        self.assertIn("error", self.post("/project/apply", [project, bad], 400))
        self.request("/project/apply", 403, "POST", Origin="https://other.invalid")


    def test_project_preview_cache_checks_source_on_hits(self):
        src = self.request("/fixture.wav", 200)
        audio = (b"audio", src)
        result = self.post("/project/init", [audio, (b"label", b"sample.wav")], 200)

        def apply(document, command, source=audio, expected=200):
            return self.post("/project/apply", [
                (b"project", document["project"].encode()),
                (b"command", json.dumps(command).encode()), source,
            ], expected)

        generated = apply(result, {"op": "generate", "seed": "2112"})
        children = json.loads(generated["project"])["groups"][0]["children"]
        take = {"op": "checkout", "revision": children[0]}
        first = apply(generated, take)
        self.assertEqual(self.preview_cache, "miss")
        second = apply(first, {"op": "checkout", "revision": children[1]})
        wrong = (b"audio", src[:-1] + bytes([src[-1] ^ 1]))
        self.assertIn("digest", apply(second, take, wrong, 400)["error"].lower())
        revisited = apply(second, take)
        self.assertEqual(self.preview_cache, "hit")
        self.assertEqual(first["preview"], revisited["preview"])


    def test_binary_preview_matches_json_audio_and_spectrum(self):
        mime = "application/vnd.morpheus.preview-v1"
        source = self.request("/fixture.wav", 200)
        audio = (b"audio", source)
        initial = self.post("/project/init", [audio, (b"label", "Dépôt".encode())], 200)
        recipe = json.loads((ROOT / "examples/cut.json").read_text())
        command = (b"command", json.dumps({"op": "edit", "recipe": recipe}).encode())
        edited = self.post("/project/apply", [audio, (b"project", initial["project"].encode()),
                                              command], 200)
        project = (b"project", edited["project"].encode())
        baseline = self.post("/project/open", [project, audio], 200)
        binary = self.post("/project/open", [project, audio], 200, mime)
        self.assertEqual(self.response_type, mime)
        header_bytes = int.from_bytes(binary[:4], "little")
        offset = 4 + header_bytes
        header = json.loads(binary[4:offset])
        self.assertEqual(header["project"], baseline["project"])
        for key in ("preview", "original"):
            for field in ("audio", "pixels"):
                size = header[key][{"audio": "audio_bytes", "pixels": "pixel_bytes"}[field]]
                expected = base64.b64decode(baseline[key][field])
                self.assertEqual(binary[offset:offset + size], expected)
                offset += size
        self.assertEqual(offset, len(binary))
        self.assertLess(len(binary), sum(len(preview["audio"]) + len(preview["pixels"])
                                        for preview in (baseline["preview"], baseline["original"])))
        self.assertEqual(self.post("/project/inspect", [project], 200, mime)["project"],
                         edited["project"])
        self.assertIn("error", self.post("/project/open", [project, (b"audio", b"bad")], 400, mime))


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1], verbosity=2)
