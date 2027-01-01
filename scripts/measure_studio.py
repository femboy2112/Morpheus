"""Measure Chromium pointer-release latency and studio HTTP transfer."""
import argparse
from contextlib import contextmanager
import json
import math
import os
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
import wave

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]


@contextmanager
def studio(script, binary, cache):
    env = {**os.environ, "MORPHEUS_PREVIEW_CACHE_BYTES": str(cache)}
    command = [sys.executable, script, "--binary", binary, "--port", "0"]
    process = subprocess.Popen(command, env=env, stdout=subprocess.PIPE, text=True)
    try:
        url = process.stdout.readline().strip()
        if not url.startswith("http://127.0.0.1:"):
            raise RuntimeError("Studio did not start")
        yield url
    finally:
        process.terminate()
        process.wait(5)


def sample(page, selector, event, action, route):
    # Use one browser clock for input and first painted frame. A second rAF
    # allows the updated canvas to pass through the first paint opportunity.
    page.evaluate("""([selector, event]) => {
      window.measuredPreview = new Promise(resolve => {
        document.querySelector(selector).addEventListener(event, () => {
          const start = performance.now();
          const button = document.querySelector('#export');
          let pending = false;
          const observe = new MutationObserver(() => {
            if (button.disabled) pending = true;
            if (pending && !button.disabled) {
              observe.disconnect();
              requestAnimationFrame(() => requestAnimationFrame(() => {
                resolve(performance.now() - start);
              }));
            }
          });
          observe.observe(button, {attributes: true, attributeFilter: ['disabled']});
        }, {capture: true, once: true});
      });
    }""", [selector, event])
    with page.expect_response(lambda response: response.url.endswith(route)) as awaited:
        action()
    response = awaited.value
    if not response.ok:
        raise RuntimeError(f"Preview failed: {response.status} {response.text()}")
    page.locator("#export:enabled").wait_for()
    if page.locator("#status.warning").count():
        raise RuntimeError(page.locator("#status").inner_text())
    resource = page.evaluate("""url => {
      const entries = performance.getEntriesByName(url);
      const last = entries[entries.length - 1];
      return last ? {duration_ms: last.duration, encoded_bytes: last.encodedBodySize} : null;
    }""", response.url)
    return {
        "resource_timing": resource,
        "input_to_paint_ms": round(page.evaluate("window.measuredPreview"), 2),
        "response_bytes": int(response.headers["content-length"]),
        "response_type": response.headers["content-type"],
        "server_timing": response.headers.get("server-timing"),
        "preview_cache": response.headers.get("x-morpheus-preview-cache"),
    }


def measure(browser, url, source, repeats, legacy, json_preview):
    page = browser.new_page(viewport={"width": 1366, "height": 768})
    try:
        if json_preview:
            page.add_init_script("""(() => {
              const fetchPreview = window.fetch;
              window.fetch = (url, options) => {
                if (typeof url === 'string' && url.startsWith('/project/') && options?.method === 'POST') {
                  const headers = new Headers(options.headers);
                  headers.set('Accept', 'application/json');
                  options = {...options, headers};
                }
                return fetchPreview(url, options);
              };
            })();""")
        page.goto(url)
        page.locator("#export:enabled").wait_for()
        if source is not None:
            page.locator("#audioFile").set_input_files(source)
            page.locator("#export:enabled").wait_for()
        canvas = page.locator("#spectrum")
        canvas.scroll_into_view_if_needed()
        rect = canvas.bounding_box()
        if not rect:
            raise RuntimeError("Spectrogram is hidden")
        route = "/process" if legacy else "/project/apply"
        drags = []
        for i in range(repeats + 1):
            page.mouse.move(rect["x"] + rect["width"] * .26, rect["y"] + rect["height"] * .40)
            page.mouse.down()
            page.mouse.move(rect["x"] + rect["width"] * .44, rect["y"] + rect["height"] * .63 + i)
            drags.append(sample(page, "#spectrum", "pointerup", page.mouse.up, route))
            if page.locator("#count").inner_text() != str(i + 1):
                raise RuntimeError("Preview did not publish the edited region")
        results = {"edits": drags}
        if source is None and not legacy:
            page.locator("#vary").click()
            page.locator("#take1:enabled").wait_for()
            results["siblings"] = [
                sample(page, f"#take{i}", "click", page.locator(f"#take{i}").click, route)
                for i in (1, 2, 1, 2, 1, 2)
            ]
        return results
    finally:
        page.close()


def summary(sequence):
    values = sorted(value["input_to_paint_ms"] for value in sequence)
    return {"median_ms": median(values), "p95_ms": values[math.ceil(.95 * len(values)) - 1]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, nargs="?", default=ROOT / "target/release/morpheus")
    parser.add_argument("--baseline-studio", type=Path)
    parser.add_argument("--baseline-binary", type=Path)
    parser.add_argument("--cache-bytes", type=int, default=32 * 1024 * 1024)
    parser.add_argument("--compare-json-preview", action="store_true",
                        help="also run the current studio requesting the legacy JSON transport")
    parser.add_argument("--repeats", type=int, default=5)
    args = parser.parse_args()
    if bool(args.baseline_studio) != bool(args.baseline_binary) or args.repeats < 1:
        parser.error("Supply both baseline paths and a positive repeat count")
    builds = [("candidate", ROOT / "scripts/studio.py", args.binary.resolve())]
    if args.compare_json_preview:
        builds.append(("candidate-json", ROOT / "scripts/studio.py", args.binary.resolve()))
    if args.baseline_binary:
        builds.append(("baseline", args.baseline_studio.resolve(), args.baseline_binary.resolve()))

    with TemporaryDirectory(prefix="morpheus-studio-measure-") as directory, sync_playwright() as pw:
        short, long = Path(directory) / "small.wav", Path(directory) / "large.wav"
        subprocess.run([args.binary.resolve(), "fixture", short], check=True)
        with wave.open(str(short)) as reader:
            pcm = reader.readframes(reader.getnframes())
        with wave.open(str(long), "wb") as writer:
            writer.setparams((2, 2, 96000, 0, "NONE", "not compressed"))
            writer.writeframes(pcm * 30)
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM_PATH"))
        rows = []
        try:
            for name, script, binary in builds:
                # Start a fresh service per file size to separate the caches.
                for file, seconds, rate in [(None, 4, 24000), (long, 30, 96000)]:
                    with studio(script, binary, args.cache_bytes) as url:
                        cases = measure(browser, url, file, args.repeats, name == "baseline",
                                        name == "candidate-json")
                    for case, values in cases.items():
                        rows.append({"build": name, "case": case, "seconds": seconds, "rate": rate,
                                     "first": values[0], "repeats": values[1:],
                                     **summary(values[1:])})
            print(json.dumps({"machine": platform.machine(), "kernel": platform.release(),
                              "chromium": browser.version, "viewport": [1366, 768], "rows": rows},
                             indent=2))
        finally:
            browser.close()


if __name__ == "__main__":
    main()
