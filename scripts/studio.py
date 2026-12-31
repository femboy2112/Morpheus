"""Serve the local editor using a built Morpheus CLI and Python 3.10+."""

import argparse
import base64
from email.parser import BytesHeaderParser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
from threading import BoundedSemaphore

ROOT = Path(__file__).resolve().parents[1]
WEB = ROOT / "web"
ASSETS = {
    "/": ("index.html", "text/html; charset=utf-8"),
    "/style.css": ("style.css", "text/css; charset=utf-8"),
    "/app.js": ("app.js", "text/javascript; charset=utf-8"),
}
MAX_BODY = 13 * 1024 * 1024
PGM_HEADER = b"P5\n960 384\n255\n"
RENDER_SLOT = BoundedSemaphore(1)


def parts(headers, body):
    """Only accept the two browser FormData parts. Never use client filenames."""
    boundary = headers.get_boundary() or ""
    if (headers.get_content_type() != "multipart/form-data" or
            not re.fullmatch(r"[A-Za-z0-9._-]{1,100}", boundary)):
        raise ValueError("Expected a multipart form")
    delimiter = b"--" + boundary.encode("ascii")
    sections = body.split(delimiter, 4)
    if len(sections) != 4 or sections[0] or sections[-1] not in (b"--", b"--\r\n"):
        raise ValueError("Expected two form fields")
    fields = {}
    for section in sections[1:-1]:
        if not section.startswith(b"\r\n") or not section.endswith(b"\r\n"):
            raise ValueError("Missing form separator")
        h, sep, payload = section[2:-2].partition(b"\r\n\r\n")
        if not sep or len(h) > 8192:
            raise ValueError("Invalid form headers")
        meta = BytesHeaderParser().parsebytes(h)
        key = meta.get_param("name", header="content-disposition")
        if key not in ("audio", "brushes") or key in fields:
            raise ValueError("Expected audio and brushes")
        fields[key] = payload
    if len(fields["brushes"]) > 65500:
        raise ValueError("Recipe exceeds the size limit")
    # Keep Rust as the authority for numbers and validation. Reject attempts
    # to splice extra fields into the wrapper by first requiring a JSON array.
    if not isinstance(json.loads(fields["brushes"].decode("utf-8")), list):
        raise ValueError("Expected a list of regions")
    return fields["audio"], b'{"version":1,"brushes":' + fields["brushes"] + b'}'


def cli(binary, *args):
    result = subprocess.run([binary, *args], capture_output=True, timeout=60)
    if result.returncode:
        raise ValueError(result.stderr.decode("utf-8", "replace").strip()[:500])
    return result.stdout


def preview(binary, audio, recipe, seed=None):
    with TemporaryDirectory(prefix="morpheus-") as folder:
        path = Path(folder)
        source, edit = path / "source.wav", path / "edit.json"
        output, pgm = path / "result.wav", path / "result.pgm"
        source.write_bytes(audio)
        edit.write_bytes(recipe)
        if seed is not None:
            return json.loads(cli(binary, "suggest", source, edit, seed))
        report = json.loads(cli(binary, "render", source, edit, output))
        cli(binary, "analyze", output, pgm)
        data = pgm.read_bytes()
        if not data.startswith(PGM_HEADER) or len(data) != len(PGM_HEADER) + 960 * 384:
            raise ValueError("Unexpected spectrum returned by engine")
        report["pixels"] = base64.b64encode(data[len(PGM_HEADER):]).decode("ascii")
        report["audio"] = base64.b64encode(output.read_bytes()).decode("ascii")
        return report


class Studio(BaseHTTPRequestHandler):
    timeout = 15

    def reply(self, status, mime, data):
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        self.send_header("Content-Security-Policy", "default-src 'self'; "
                         "style-src 'self' 'unsafe-inline'; media-src 'self' blob:; "
                         "img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'; "
                         "object-src 'none'; form-action 'none'")
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass  # a newer preview superseded this one

    def error(self, status, message):
        self.reply(status, "application/json", json.dumps({"error": message}).encode())

    def local(self, post=False):
        host = f"127.0.0.1:{self.server.server_port}"
        if (self.headers.get_all("Host") != [host] or
                (post and self.headers.get_all("Origin") != ["http://" + host])):
            self.error(403, "Open the editor from its printed local URL")
            return False
        return True

    def do_GET(self):
        if not self.local():
            return
        if self.path == "/fixture.wav":
            self.reply(200, "audio/wav", self.server.fixture)
        elif self.path in ASSETS:
            name, mime = ASSETS[self.path]
            self.reply(200, mime, (WEB / name).read_bytes())
        else:
            self.error(404, "Unknown asset")

    def do_POST(self):
        if not self.local(post=True):
            return
        suggest = re.fullmatch(r"/suggest/([0-9]{1,20})", self.path)
        if self.path != "/process" and not suggest:
            return self.error(404, "Unknown operation")
        length = self.headers.get("Content-Length", "")
        if ("Transfer-Encoding" in self.headers or self.headers.get_all("Content-Length") != [length]
                or not re.fullmatch("[0-9]{1,8}", length) or not 0 < int(length) <= MAX_BODY):
            return self.error(413, "Expected a WAV up to 12 MiB plus a recipe")
        if not RENDER_SLOT.acquire(timeout=10):
            return self.error(503, "Renderer busy. Try again shortly.")
        try:
            audio, recipe = parts(self.headers, self.rfile.read(int(length)))
            result = preview(self.server.binary, audio, recipe, suggest[1] if suggest else None)
            self.reply(200, "application/json", json.dumps(result).encode())
        except (ValueError, RecursionError) as exc:
            self.error(400, str(exc)[:500])
        except (OSError, subprocess.TimeoutExpired):
            self.error(500, "Could not complete local render")
        finally:
            RENDER_SLOT.release()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/morpheus")
    parser.add_argument("--port", type=int, default=8765, help="0 chooses a free port")
    options = parser.parse_args()
    binary = options.binary.resolve()
    if not binary.is_file():
        parser.error("Build with cargo build --release --locked or supply --binary PATH")
    with TemporaryDirectory(prefix="morpheus-fixture-") as folder:
        source = Path(folder) / "probe.wav"
        cli(binary, "fixture", source)
        fixture = source.read_bytes()
    with ThreadingHTTPServer(("127.0.0.1", options.port), Studio) as server:
        server.binary, server.fixture = binary, fixture
        print(f"http://127.0.0.1:{server.server_port}/", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
