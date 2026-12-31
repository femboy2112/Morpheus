"""Measure offline process times including CLI startup, local I/O and exit."""
import json
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter
import wave

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/morpheus").resolve()


def invoke(*args):
    start = perf_counter()
    subprocess.run([BIN, *args], check=True, stdout=subprocess.DEVNULL)
    return round((perf_counter() - start) * 1000, 2)


with TemporaryDirectory() as folder:
    work = Path(folder)
    small, large = work / "sweep.wav", work / "stress.wav"
    invoke("fixture", small)
    with wave.open(str(small)) as reader:
        data = reader.readframes(reader.getnframes())
    with wave.open(str(large), "wb") as writer:
        writer.setparams((2, 2, 96000, 0, "NONE", "not compressed"))
        writer.writeframes(data * 30)
    rows = []
    for src in (small, large):
        with wave.open(str(src)) as reader:
            rate = reader.getframerate()
            seconds = reader.getnframes() / rate
        recipe = work / "stress.json"
        recipe.write_text(json.dumps(dict(version=1, brushes=[
            dict(t0=0, t1=seconds, low_hz=i * 50, high_hz=i * 50 + 100, gain_db=-3)
            for i in range(128)])))
        for cmd, args in (("analyze", (src,)), ("render", (src, recipe))):
            trials = [invoke(cmd, *args, work / f"{src.stem}-{cmd}-{i}") for i in range(4)]
            rows.append(dict(command=cmd, rate=rate, seconds=seconds, first_ms=trials[0],
                             repeats_ms=trials[1:], median_repeat_ms=median(trials[1:])))
    print(json.dumps(dict(machine=platform.machine(), platform=platform.system(), rows=rows), indent=2))
