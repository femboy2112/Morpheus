"""Optional end-to-end check. Requires Playwright and Chromium."""
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/morpheus").resolve()


def run(page, url, tmp):
    errors = []
    page.on("pageerror", lambda err: errors.append(str(err)))
    page.set_default_timeout(10000)
    page.goto(url)

    def ready():
        page.locator("#export:enabled").wait_for()
        assert not page.locator("#status.warning").count(), page.locator("#status").inner_text()

    def click(selector):
        page.locator("#" + selector).click()
        ready()

    def save(selector, path):
        with page.expect_download() as saved:
            click(selector)
        saved.value.save_as(path)

    def count(n):
        assert page.locator("#count").inner_text() == str(n)

    ready()
    count(0)
    rect = page.locator("#spectrum").bounding_box()
    page.mouse.move(rect["x"] + rect["width"] * 0.4, rect["y"] + rect["height"] * 0.3)
    page.mouse.down()
    page.mouse.move(rect["x"] + rect["width"] * 0.7, rect["y"] + rect["height"] * 0.7)
    page.mouse.up()
    ready()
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
    click("clear")
    count(0)
    page.locator("#recipeFile").set_input_files(edit)
    ready()
    count(3)
    page.locator("#audioFile").set_input_files(edit)
    page.locator("#status.warning").wait_for()
    count(3)
    page.locator("#audioFile").set_input_files(probe)
    ready()
    count(0)
    for width in (1366, 768, 390, 320):
        page.set_viewport_size({"width": width, "height": 800})
        assert page.evaluate("document.body.scrollWidth <= innerWidth"), width
    assert not errors, errors


if __name__ == "__main__":
    command = [sys.executable, str(ROOT / "scripts/studio.py"), "--binary", BIN, "--port", "0"]
    server = subprocess.Popen(command, stdout=subprocess.PIPE, text=True)
    try:
        url = server.stdout.readline().strip()
        assert url.startswith("http://127.0.0.1:")
        with sync_playwright() as pw, TemporaryDirectory() as tmp:
            browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM_PATH"))
            run(browser.new_page(viewport={"width": 1366, "height": 800}), url, Path(tmp))
            browser.close()
        print("Browser round trip passed")
    finally:
        server.terminate()
        server.wait(timeout=5)
