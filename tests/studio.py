"""Check the loopback service, restricted routes and input handling with stdlib."""
import http.client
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
        for path in ("/", "/style.css", "/app.js", "/fixture.wav"):
            self.request(path, 200)
        for path in ("/.git/config", "/../Cargo.toml", "/web/", "/process"):
            self.request(path, 404)
        self.request("/", 403, Host="other.invalid")
        self.request("/process", 403, "POST")
        self.request("/process", 403, "POST", Origin="https://other.invalid")
        self.request("/process", 413, "POST", Origin=self.url, **{"Content-Length":"99999999"})
        self.request("/process", 400, "POST", b"bad", Origin=self.url)

    def test_multipart(self):
        src = self.request("/fixture.wav", 200)
        def post(fields, expected):
            body = b"".join(
                b'--probe-boundary\r\nContent-Disposition: form-data; name="' + key
                + b'"\r\n\r\n' + item + b'\r\n' for key, item in fields)
            return json.loads(self.request("/suggest/1", expected, "POST",
                              body + b"--probe-boundary--", Origin=self.url,
                              **{"Content-Type":"multipart/form-data; boundary=probe-boundary"}))
        audio = (b"audio", src)
        edits = (b"brushes", b"[]")
        self.assertEqual(len(post([audio, edits], 200)), 6)
        for parts in ([audio, audio], [edits, edits], [audio], [audio, (b"brushes", b"{}")],
                      [audio, (b"brushes", b"[[1,2,3,4,5]]")], [(b"audio", b"broken"), edits]):
            self.assertIn("error", post(parts, 400))


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1], verbosity=2)
