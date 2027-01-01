"""Optional end-to-end check. Requires Playwright and Chromium."""
import json
import os
from pathlib import Path
import subprocess
from struct import iter_unpack
import sys
from tempfile import TemporaryDirectory
from urllib.parse import urlparse
import wave

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/morpheus").resolve()
LAPTOP = {"width": 1366, "height": 768}
PREVIEW_MIME = "application/vnd.morpheus.preview-v1"


def ready(page):
    page.locator("#export:enabled").wait_for()
    assert not page.locator("#status.warning").count(), page.locator("#status").inner_text()


def press(page, control):
    page.locator("#" + control).click()
    ready(page)


def save_file(page, control, path):
    with page.expect_download() as saved:
        press(page, control)
    saved.value.save_as(path)


def delayed_preview(page):
    # Return a real, completed engine response after cancellation. Deliberately
    # ignore that request's AbortSignal at the transport layer to verify that
    # the studio itself refuses to publish its old project or preview.
    page.evaluate("""() => {
        const fetchOriginal = window.fetch;
        window.fetch = async (url, options) => {
            if (url !== '/project/apply') return fetchOriginal(url, options);
            window.fetch = fetchOriginal;
            window.firstPreviewSignal = options.signal;
            const response = await fetchOriginal(url, { ...options, signal: undefined });
            const result = await response.arrayBuffer();
            await new Promise(resolve => { window.finishLatePreview = resolve; });
            const read = async () => {
                window.latePreviewRead = true;
                return result;
            };
            return {
                ok: response.ok, headers: response.headers,
                arrayBuffer: read,
                json: async () => JSON.parse(new TextDecoder().decode(await read()))
            };
        };
    }""")
    snapshot = """() => [
        document.querySelector('#revisions').value,
        document.querySelector('#player').src,
        document.querySelector('#spectrum').toDataURL()
    ]"""
    previous = page.evaluate(snapshot)
    page.locator("#clear").click()
    page.wait_for_function("() => typeof window.finishLatePreview === 'function'")
    press(page, "cancelPreview")
    assert page.evaluate("window.firstPreviewSignal.aborted")
    assert page.evaluate(snapshot) == previous

    page.locator("#db").fill("-31")
    page.locator("#db").press("Enter")
    ready(page)
    updated = page.evaluate(snapshot)
    assert all(before != after for before, after in zip(previous, updated))
    page.evaluate("window.finishLatePreview()")
    page.wait_for_function("() => window.latePreviewRead === true")
    assert page.evaluate(snapshot) == updated
    assert not page.locator("#status.warning").count()


def preview_transport(page):
    route_pattern = "**/project/apply"
    for payload, diagnostic in (
        (b"\xff" * 4, "Invalid preview header length"),
        (b"\x02\x00\x00\x00{}trailing", "Unexpected bytes after the preview"),
    ):
        page.route(route_pattern, lambda route: route.fulfill(
            status=200, content_type=PREVIEW_MIME, body=payload))
        before = page.locator("#revisions").input_value()
        page.locator("#clear").click()
        page.locator("#status.warning").wait_for()
        assert diagnostic in page.locator("#status").inner_text()
        assert page.locator("#revisions").input_value() == before
        assert page.locator("#count").inner_text() == "3"
        page.unroute(route_pattern)

    page.route(route_pattern, lambda route: route.continue_(
        headers={**route.request.headers, "accept": "application/json"}))
    with page.expect_response(lambda response: response.url.endswith("/project/apply")) as legacy:
        press(page, "clear")
    assert legacy.value.headers["content-type"] == "application/json"
    assert page.locator("#count").inner_text() == "0"
    page.unroute(route_pattern)


def match_audition(page, original, edited, tmp):
    def signal_level(path):
        with wave.open(str(path), "rb") as wav:
            channels, frames = wav.getnchannels(), wav.getnframes()
            squares = sum(value * value for (value,) in iter_unpack("<h", wav.readframes(frames)))
        return (squares / (channels * frames)) ** 0.5

    source_rms, edit_rms = signal_level(original), signal_level(edited)
    assert 0 < edit_rms < source_rms
    press(page, "matchLevel")
    press(page, "source")
    page.wait_for_function("expected => Math.abs(document.querySelector('#player').volume - expected) < 1e-7",
                           arg=edit_rms / source_rms)
    result = tmp / "level-matched-export.wav"
    save_file(page, "export", result)
    assert result.read_bytes() == edited.read_bytes()
    press(page, "edited")
    page.wait_for_function("() => document.querySelector('#player').volume === 1")
    press(page, "matchLevel")
    assert not page.locator("#monitorGain").is_visible()


def run(page, url, tmp):
    errors = []
    page.on("pageerror", lambda err: errors.append(str(err)))
    page.set_default_timeout(10000)
    with page.expect_response(lambda response: response.url.endswith("/project/init")) as opened:
        page.goto(url)
    assert opened.value.headers["content-type"] == PREVIEW_MIME

    def click(selector):
        press(page, selector)

    def save(selector, path):
        save_file(page, selector, path)

    def count(n):
        assert page.locator("#count").inner_text() == str(n)

    ready(page)
    count(0)
    rect = page.locator("#spectrum").bounding_box()
    page.mouse.move(rect["x"] + rect["width"] * 0.4, rect["y"] + rect["height"] * 0.3)
    page.mouse.down()
    page.mouse.move(rect["x"] + rect["width"] * 0.7, rect["y"] + rect["height"] * 0.7)
    page.mouse.up()
    ready(page)
    count(1)
    click("play")
    page.locator("#play.playing").wait_for()
    page.locator("#player").evaluate("""audio => new Promise((resolve, reject) => {
        if (audio.currentTime > 0.05) return resolve();
        const timer = setTimeout(() => reject(Error('Audio failed to advance')), 3000);
        audio.addEventListener('timeupdate', () => {
            if (audio.currentTime > 0.05) { clearTimeout(timer); resolve(); }
        });
    })""")
    click("source")
    page.locator("#play.playing").wait_for()
    assert not page.locator("#player").evaluate("el => el.paused")
    click("edited")
    click("stop")
    click("undo")
    count(0)
    click("redo")
    count(1)
    click("vary")
    click("take2")
    count(2)
    click("take4")
    count(2)
    click("parent")
    count(1)
    click("take1")
    click("branch")
    click("take6")
    click("done")
    count(3)
    edit, wav = tmp / "recipe.json", tmp / "edit.wav"
    save("save", edit)
    save("export", wav)
    assert len(json.loads(edit.read_bytes())["brushes"]) == 3
    probe, replay = tmp / "probe.wav", tmp / "replay.wav"
    subprocess.run([BIN, "fixture", probe], check=True)
    subprocess.run([BIN, "render", probe, edit, replay], check=True)
    assert wav.read_bytes() == replay.read_bytes(), "UI/CLI mismatch"
    match_audition(page, probe, wav, tmp)
    delayed_preview(page)
    preview_transport(page)
    count(0)
    page.locator("#recipeFile").set_input_files(edit)
    ready(page)
    count(3)
    page.locator("#audioFile").set_input_files(edit)
    page.locator("#status.warning").wait_for()
    count(3)
    page.once("dialog", lambda dialog: dialog.accept())
    page.locator("#audioFile").set_input_files(probe)
    ready(page)
    count(0)
    for width in (1366, 768, 390, 320):
        page.set_viewport_size({"width": width, "height": 800})
        assert page.evaluate("document.body.scrollWidth <= innerWidth"), width
    assert not errors, errors


def capture(page):
    screenshot_folder = os.environ.get("MORPHEUS_SCREENSHOTS")
    assert page.locator("#spectrum").evaluate("""canvas => {
        const pixels = canvas.getContext('2d').getImageData(0, 0, 960, 384).data;
        return pixels.some((value, index) => index % 4 === 0 && value > 180);
    }"""), "diagnostic spectrum is blank"
    screenshot_dir = Path(screenshot_folder) if screenshot_folder else None
    if screenshot_dir:
        screenshot_dir.mkdir(parents=True, exist_ok=True)
    for mode, width in (("laptop", 1366), ("phone", 390), ("compact", 320)):
        page.set_viewport_size({"width": width, "height": 768})
        assert page.evaluate("document.body.scrollWidth <= innerWidth"), width
        assert page.locator("#take5").is_visible()
        if screenshot_dir and mode != "compact":
            page.screenshot(path=screenshot_dir / f"mnemosyne-{mode}.png", full_page=True)
    page.set_viewport_size(LAPTOP)


def author_project(page, url, tmp):
    page.goto(url)
    ready(page)
    # Same PCM geometry as the stock sweep, but different exact source bytes.
    # This forces an explicit relink after the studio and browser both restart.
    source = bytearray((tmp / "probe.wav").read_bytes())
    source[-2] ^= 1
    (tmp / "custom.wav").write_bytes(source)
    (tmp / "moved.wav").write_bytes(source)
    source[-2] ^= 6
    (tmp / "wrong.wav").write_bytes(source)
    page.locator("#audioFile").set_input_files(tmp / "custom.wav")
    ready(page)
    page.locator("#recipeFile").set_input_files(ROOT / "examples/cut.json")
    ready(page)
    press(page, "vary")
    assert "2112" in page.locator("#seed").inner_text()
    press(page, "take3")
    page.locator("#recovery summary").click()
    press(page, "saveRecovery")
    press(page, "branch")
    assert "2113" in page.locator("#seed").inner_text()
    press(page, "take5")
    page.locator("#history summary").click()
    capture(page)
    press(page, "done")
    press(page, "saveRecovery")
    save_file(page, "saveProject", tmp / "saved-project.json")
    save_file(page, "export", tmp / "candidate.wav")
    project = json.loads((tmp / "saved-project.json").read_bytes())
    first, second = project["groups"]
    assert first["seed"] == "2112" and second["seed"] == "2113"
    assert first["children"][2] == second["parent"]
    assert second["children"][4] == project["head"]
    assert project["annotations"][project["head"] - 1]["decision"] == "accepted"
    sibling = first["children"][1]
    subprocess.run([BIN, "project", "render", tmp / "saved-project.json", tmp / "custom.wav",
                    tmp / "sibling-before.wav", str(sibling)], check=True)
    assert (tmp / "sibling-before.wav").read_bytes() != (tmp / "candidate.wav").read_bytes()
    return project["head"], sibling


def recover_project(context, url, tmp, head, sibling):
    page = context.pages[0]
    page.goto(url)
    ready(page)
    page.locator("#recovery summary").click()
    press(page, "recoverCurrent")
    page.locator("#pending").wait_for()
    page.locator("#relinkFile").set_input_files(tmp / "wrong.wav")
    page.locator("#status.warning").wait_for()
    assert "digest" in page.locator("#status").inner_text().lower()
    assert page.locator("#pending").is_visible()
    assert page.locator("#count").inner_text() == "0"
    page.locator("#relinkFile").set_input_files(tmp / "moved.wav")
    ready(page)
    assert page.locator("#name").inner_text() == "moved.wav"
    assert page.locator("#revisions").input_value() == str(head)
    save_file(page, "export", tmp / "candidate-after.wav")
    assert (tmp / "candidate-after.wav").read_bytes() == (tmp / "candidate.wav").read_bytes()

    page.locator("#history summary").click()
    page.select_option("#families", "0")
    press(page, "take2")
    assert page.locator("#revisions").input_value() == str(sibling)
    save_file(page, "export", tmp / "sibling-after.wav")
    assert (tmp / "sibling-after.wav").read_bytes() == (tmp / "sibling-before.wav").read_bytes()

    # A separate tab reads the same recovery token before this tab saves again.
    stale = context.new_page()
    stale.goto(url)
    ready(stale)
    stale.locator("#recovery summary").click()
    stale.locator("#recoverCurrent:enabled").wait_for()
    press(page, "fork")
    forked = int(page.locator("#revisions").input_value())
    assert forked > sibling
    page.locator("#db").focus()
    assert page.locator("#db").evaluate("input => input.matches(':focus-visible')")
    page.locator("#db").fill("-17")
    page.locator("#db").press("Enter")
    ready(page)
    assert int(page.locator("#revisions").input_value()) > forked
    press(page, "saveRecovery")
    stale.locator("#saveRecovery").click()
    stale.locator("#status.warning").wait_for()
    assert "another tab" in stale.locator("#status").inner_text().lower()
    stale.close()

    # Force a transaction abort between the read/compare and durable commit.
    page.evaluate("""() => {
        window.putRecovery = IDBObjectStore.prototype.put;
        IDBObjectStore.prototype.put = function() { this.transaction.abort(); };
    }""")
    page.locator("#saveRecovery").click()
    page.locator("#status.warning").wait_for()
    assert "could not be saved" in page.locator("#recoveryStatus").inner_text()
    page.evaluate("() => { IDBObjectStore.prototype.put = window.putRecovery; }")

    # Staged request failure and declining to replace a dirty project both
    # leave the previous project revision and audible preview in place.
    page.route("**/project/apply", lambda route: route.abort())
    page.locator("#clear").click()
    page.locator("#status.warning").wait_for()
    assert page.locator("#count").inner_text() == "2"
    page.unroute("**/project/apply")
    press(page, "clear")
    page.once("dialog", lambda dialog: dialog.dismiss())
    page.locator("#projectFile").set_input_files(tmp / "saved-project.json")
    ready(page)
    assert page.locator("#count").inner_text() == "0"
    assert "kept" in page.locator("#status").inner_text().lower()
    page.once("dialog", lambda dialog: dialog.accept())
    page.locator("#projectFile").set_input_files(tmp / "saved-project.json")
    ready(page)
    assert page.locator("#revisions").input_value() == str(head)

    page.evaluate("""() => new Promise((resolve, reject) => {
        const request = indexedDB.open('morpheus-recovery', 1);
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
            const db = request.result;
            const tx = db.transaction('project', 'readwrite');
            const store = tx.objectStore('project');
            const read = store.get('slots');
            read.onsuccess = () => store.put({ ...read.result, current: '{damaged' }, 'slots');
            tx.oncomplete = () => { db.close(); resolve(); };
            tx.onabort = () => reject(tx.error);
        };
    })""")
    press(page, "refreshRecovery")
    page.locator("#recoverCurrent").click()
    page.locator("#status.warning").wait_for()
    assert page.locator("#revisions").input_value() == str(head)
    press(page, "recoverPrevious")
    assert page.locator("#revisions").input_value() == str(head)
    save_file(page, "export", tmp / "recovered-previous.wav")
    assert (tmp / "recovered-previous.wav").read_bytes() == (tmp / "candidate.wav").read_bytes()


def start_server(port=0):
    command = [sys.executable, str(ROOT / "scripts/studio.py"), "--binary", BIN, "--port", str(port)]
    server = subprocess.Popen(command, stdout=subprocess.PIPE, text=True)
    url = server.stdout.readline().strip()
    assert url.startswith("http://127.0.0.1:")
    return server, url


def stop_server(server):
    server.terminate()
    server.wait(timeout=5)
    server.stdout.close()


if __name__ == "__main__":
    executable = os.environ.get("CHROMIUM_PATH")
    with sync_playwright() as pw, TemporaryDirectory() as folder:
        tmp = Path(folder)
        server, url = start_server()
        try:
            browser = pw.chromium.launch(executable_path=executable)
            run(browser.new_page(viewport=LAPTOP), url, tmp)
            browser.close()
            context = pw.chromium.launch_persistent_context(tmp / "profile", viewport=LAPTOP,
                                                            executable_path=executable)
            head, sibling = author_project(context.pages[0], url, tmp)
            context.close()
        finally:
            stop_server(server)

        server, url = start_server(urlparse(url).port)
        try:
            context = pw.chromium.launch_persistent_context(tmp / "profile", viewport=LAPTOP,
                                                            executable_path=executable)
            recover_project(context, url, tmp, head, sibling)
            context.close()
        finally:
            stop_server(server)
    print("Browser editing, project restart, sibling replay and recovery passed")
