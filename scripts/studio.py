"""Serve the local editor using a built Morpheus CLI and Python 3.10+."""

import argparse
import base64
from email.parser import BytesHeaderParser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
from struct import pack
import subprocess
from tempfile import TemporaryDirectory
from threading import BoundedSemaphore
from time import perf_counter

from preview_cache import MAX_PREVIEW_CACHE_BYTES, PreviewCache

ROOT = Path(__file__).resolve().parents[1]
WEB = ROOT / "web"
ASSETS = {
    "/": ("index.html", "text/html; charset=utf-8"),
    "/style.css": ("style.css", "text/css; charset=utf-8"),
    "/app.js": ("app.js", "text/javascript; charset=utf-8"),
    "/recovery.js": ("recovery.js", "text/javascript; charset=utf-8"),
}
AUDIO_LIMIT = 12 * 1024 * 1024
PROJECT_LIMIT = 8 * 1024 * 1024
LEGACY_FIELDS = {"audio": AUDIO_LIMIT, "brushes": 65500}
PROJECT_INPUTS = {
    "/project/init": ({"audio": AUDIO_LIMIT, "label": 256}, {}),
    "/project/inspect": ({"project": PROJECT_LIMIT}, {}),
    "/project/open": ({"project": PROJECT_LIMIT, "audio": AUDIO_LIMIT}, {"label": 256}),
    "/project/apply": ({"project": PROJECT_LIMIT, "command": 128 * 1024},
                       {"audio": AUDIO_LIMIT}),
}
MAX_MULTIPART_OVERHEAD = 40 * 1024
PGM_HEADER = b"P5\n960 384\n255\n"
PREVIEW_MIME = "application/vnd.morpheus.preview-v1"
RENDER_SLOT = BoundedSemaphore(1)


def parts(headers, body, required, optional):
    """Accept only the route's bounded fields. Never use client filenames."""
    boundary = headers.get_boundary() or ""
    if (headers.get_content_type() != "multipart/form-data" or
            not re.fullmatch(r"[A-Za-z0-9._-]{1,100}", boundary)):
        raise ValueError("Expected a multipart form")
    delimiter = b"--" + boundary.encode("ascii")
    # Match a boundary only at a possible multipart separator. A WAV can
    # legally contain the boundary's text any number of times.
    if not body.startswith(delimiter):
        raise ValueError("Missing first form separator")
    separator = re.compile(rb"\r\n" + re.escape(delimiter) + rb"(?=\r\n|--(?:\r\n)?\Z)")
    sections = separator.split(body[len(delimiter):], len(required) + len(optional) + 1)
    if sections[-1] not in (b"--", b"--\r\n"):
        raise ValueError("Invalid closing form separator")
    fields = {}
    limits = required | optional
    for section in sections[:-1]:
        if not section.startswith(b"\r\n"):
            raise ValueError("Missing form separator")
        h, sep, payload = section[2:].partition(b"\r\n\r\n")
        if not sep or len(h) > 8192:
            raise ValueError("Invalid form headers")
        meta = BytesHeaderParser().parsebytes(h)
        key = meta.get_param("name", header="content-disposition")
        if (key not in limits or key in fields or meta.get_content_disposition() != "form-data"
                or len(meta.get_all("Content-Disposition")) != 1):
            raise ValueError("Unexpected or repeated form field")
        if len(payload) > limits[key]:
            raise ValueError(f"{key.capitalize()} exceeds the size limit")
        fields[key] = payload
    if not required.keys() <= fields.keys():
        raise ValueError("Missing required form field")
    return fields


def legacy_recipe(brushes):
    # Keep Rust as the authority for numbers and validation. Reject attempts
    # to splice extra fields into the wrapper by first requiring a JSON array.
    if not isinstance(json.loads(brushes.decode("utf-8")), list):
        raise ValueError("Expected a list of regions")
    return b'{"version":1,"brushes":' + brushes + b'}'


def cli(binary, *args):
    result = subprocess.run([binary, *args], capture_output=True, timeout=60)
    if result.returncode:
        raise ValueError(result.stderr.decode("utf-8", "replace").strip()[:500])
    return result.stdout


def preview_data(report, output, pgm):
    data = pgm.read_bytes()
    if not data.startswith(PGM_HEADER) or len(data) != len(PGM_HEADER) + 960 * 384:
        raise ValueError("Unexpected spectrum returned by engine")
    report["pixels"] = data[len(PGM_HEADER):]
    report["audio"] = output.read_bytes()
    return report



def json_preview(preview):
    return {**preview,
            "audio": base64.b64encode(preview["audio"]).decode("ascii"),
            "pixels": base64.b64encode(preview["pixels"]).decode("ascii")}


def json_bytes(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def project_response(result, binary):
    if not result.get("preview"):
        return "application/json", json_bytes(result)
    metadata = result.copy()
    payloads = []
    for key in ("preview", "original"):
        if not result.get(key):
            continue
        preview = result[key]
        if binary:
            report = preview.copy()
            audio, pixels = report.pop("audio"), report.pop("pixels")
            report.update(audio_bytes=len(audio), pixel_bytes=len(pixels))
            metadata[key] = report
            payloads.extend((audio, pixels))
        else:
            metadata[key] = json_preview(preview)
    if binary:
        header = json_bytes(metadata)
        return PREVIEW_MIME, (pack("<I", len(header)), header, *payloads)
    return "application/json", json_bytes(metadata)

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
        return preview_data(report, output, pgm)


def project_preview(binary, path, document, source):
    output, pgm = path / "result.wav", path / "result.pgm"
    report = json.loads(cli(binary, "project", "preview", document, source, output, pgm))
    return preview_data(report, output, pgm)


def project_operation(binary, route, fields, cache):
    with TemporaryDirectory(prefix="morpheus-project-") as folder:
        path = Path(folder)
        source, incoming = path / "source.wav", path / "incoming.json"
        document, command = path / "project.json", path / "command.json"
        audio = fields.get("audio")
        if audio is not None:
            source.write_bytes(audio)
        if "project" in fields:
            incoming.write_bytes(fields["project"])

        if route == "/project/init":
            cli(binary, "project", "init", source, document, fields["label"].decode("utf-8"))
            text = document.read_text(encoding="utf-8")
            result, state = cache.preview(binary, text, audio,
                                          lambda: project_preview(binary, path, document, source))
            return {"project": text, "preview": result}, state
        if route == "/project/inspect":
            cli(binary, "project", "inspect", incoming)
            return {"project": incoming.read_bytes().decode("utf-8")}, None
        if route == "/project/open":
            if "label" in fields:
                cli(binary, "project", "relink", incoming, source,
                    fields["label"].decode("utf-8"), document)
            else:
                document = incoming
            text = document.read_bytes().decode("utf-8")
            edited = project_preview(binary, path, document, source)
            # An import revision can contain a nonempty recipe. Always compare
            # with the WAV itself, even in projects created by the CLI.
            state = json.loads(text)
            recipe = state["revisions"][state["head"] - 1]["recipe"]
            original = preview(binary, audio, b'{"version":1,"brushes":[]}') if recipe["brushes"] else None
            return {"project": text, "preview": edited, "original": original}, None

        command.write_bytes(fields["command"])
        args = (source,) if audio is not None else ()
        cli(binary, "project", "apply", incoming, command, document, *args)
        old = json.loads(fields["project"])
        text = document.read_text(encoding="utf-8")
        new = json.loads(text)
        if old["head"] != new["head"]:
            if audio is None:
                raise ValueError("A source WAV is required to preview this revision")
            new_recipe = new["revisions"][new["head"] - 1]["recipe"]
            old_recipe = old["revisions"][old["head"] - 1]["recipe"]
            if new_recipe != old_recipe:
                result, state = cache.preview(binary, text, audio,
                                              lambda: project_preview(binary, path, document, source))
                return {"project": text, "preview": result}, state
        return {"project": text}, None


class Studio(BaseHTTPRequestHandler):
    timeout = 15

    def reply(self, status, mime, data, timing=None, cache_state=None):
        self.send_response(status)
        self.send_header("Content-Type", mime)
        chunks = (data,) if isinstance(data, bytes) else data
        self.send_header("Content-Length", str(sum(map(len, chunks))))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        if timing:
            self.send_header("Server-Timing", timing)
        if cache_state:
            self.send_header("X-Morpheus-Preview-Cache", cache_state)
        self.send_header("Content-Security-Policy", "default-src 'self'; "
                         "style-src 'self' 'unsafe-inline'; media-src 'self' blob:; "
                         "img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'; "
                         "object-src 'none'; form-action 'none'")
        self.end_headers()
        try:
            for chunk in chunks:
                self.wfile.write(chunk)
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
        is_project = self.path in PROJECT_INPUTS
        if self.path != "/process" and not suggest and not is_project:
            return self.error(404, "Unknown operation")
        required, optional = PROJECT_INPUTS.get(self.path, (LEGACY_FIELDS, {}))
        max_body = sum(required.values()) + sum(optional.values()) + MAX_MULTIPART_OVERHEAD
        length = self.headers.get("Content-Length", "")
        if ("Transfer-Encoding" in self.headers or self.headers.get_all("Content-Length") != [length]
                or not re.fullmatch("[0-9]{1,8}", length) or not 0 < int(length) <= max_body):
            return self.error(413, "Request exceeds the size limit")
        start = perf_counter()
        if not RENDER_SLOT.acquire(timeout=10):
            return self.error(503, "Renderer busy. Try again shortly.")
        try:
            acquired = perf_counter()
            body = self.rfile.read(int(length))
            if len(body) != int(length):
                raise ValueError("Request ended before the declared length")
            fields = parts(self.headers, body, required, optional)
            prepared = perf_counter()
            cache_state = None
            if is_project:
                result, cache_state = project_operation(
                    self.server.binary, self.path, fields, self.server.preview_cache)
            else:
                result = preview(self.server.binary, fields["audio"],
                                 legacy_recipe(fields["brushes"]), suggest[1] if suggest else None)
            processed = perf_counter()
            if is_project:
                mime, data = project_response(result, self.headers.get("Accept") == PREVIEW_MIME)
            else:
                mime, data = "application/json", json_bytes(result if suggest else json_preview(result))
            encoded = perf_counter()
            self.reply(200, mime, data,
                       f"queue;dur={(acquired-start)*1000:.2f}, "
                       f"body;dur={(prepared-acquired)*1000:.2f}, "
                       f"engine;dur={(processed-prepared)*1000:.2f}, "
                       f"encoding;dur={(encoded-processed)*1000:.2f}", cache_state)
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
    try:
        cache_size = int(os.environ.get("MORPHEUS_PREVIEW_CACHE_BYTES", MAX_PREVIEW_CACHE_BYTES))
        cache = PreviewCache(cache_size)
    except ValueError:
        parser.error("MORPHEUS_PREVIEW_CACHE_BYTES must be an integer from 0 to 33554432")
    binary = options.binary.resolve()
    if not binary.is_file():
        parser.error("Build with cargo build --release --locked or supply --binary PATH")
    with TemporaryDirectory(prefix="morpheus-fixture-") as folder:
        source = Path(folder) / "probe.wav"
        cli(binary, "fixture", source)
        fixture = source.read_bytes()
    with ThreadingHTTPServer(("127.0.0.1", options.port), Studio) as server:
        server.binary, server.fixture, server.preview_cache = binary, fixture, cache
        print(f"http://127.0.0.1:{server.server_port}/", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
