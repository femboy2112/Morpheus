"""Check the loopback service, restricted routes and input handling with stdlib."""
import http.client
import hashlib
import json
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
            stdout=subprocess.PIPE, text=True)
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

    def post(self, path, fields, expected):
        body = b"".join(
            b'--probe-boundary\r\nContent-Disposition: form-data; name="' + key
            + b'"; filename="../../outside.wav"\r\n\r\n' + item + b'\r\n'
            for key, item in fields)
        return json.loads(self.request(path, expected, "POST", body + b"--probe-boundary--",
                          Origin=self.url,
                          **{"Content-Type": "multipart/form-data; boundary=probe-boundary"}))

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


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1], verbosity=2)
