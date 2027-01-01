"""Measure Linux CLI wall time, peak RSS and output agreement."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import platform
import shutil
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from threading import Event, Thread
from time import perf_counter
import wave

ROOT = Path(__file__).resolve().parents[1]


def invoke(binary, *args, stdout=subprocess.DEVNULL):
    command = [binary, *args]
    peak_rss_kib = 0
    done = Event()

    def sample_rss(pid):
        nonlocal peak_rss_kib
        # Read the CLI's post-exec high-water mark. wait4 can include
        # pages from this Python process inherited immediately before exec.
        status = Path(f"/proc/{pid}/status")
        while not done.is_set():
            try:
                for line in status.read_text().splitlines():
                    if line.startswith("VmHWM:"):
                        peak_rss_kib = max(peak_rss_kib, int(line.split()[1]))
                        break
            except (FileNotFoundError, ProcessLookupError):
                break
            done.wait(0.002)

    start = perf_counter()
    with subprocess.Popen(command, stdout=stdout) as process:
        sampler = Thread(target=sample_rss, args=(process.pid,))
        sampler.start()
        try:
            status = process.wait()
            elapsed = (perf_counter() - start) * 1000
        finally:
            done.set()
            sampler.join()
        if status:
            raise subprocess.CalledProcessError(status, command)
    return {"ms": round(elapsed, 2), "sampled_peak_rss_kib": peak_rss_kib or None}


def measure(binary, reference, repeats, work):
    small, large = work / "sweep.wav", work / "stress.wav"
    invoke(binary, "fixture", small)
    with wave.open(str(small)) as reader:
        data = reader.readframes(reader.getnframes())
    with wave.open(str(large), "wb") as writer:
        writer.setparams((2, 2, 96000, 0, "NONE", "not compressed"))
        writer.writeframes(data * 30)

    builds = {"candidate": binary}
    if reference:
        builds["reference"] = reference
    rows = []
    for src in (small, large):
        with wave.open(str(src)) as reader:
            rate = reader.getframerate()
            seconds = reader.getnframes() / rate
        recipe = work / "stress.json"
        recipe.write_text(json.dumps(dict(version=1, brushes=[
            dict(t0=0, t1=seconds, low_hz=i * 50, high_hz=i * 50 + 100, gain_db=-3)
            for i in range(128)])))
        # Seeded selection also consumes the spectrogram. Use the ordinary
        # brush recipe since a variation needs room for one more region.
        branch_args = (src, ROOT / "examples/cut.json", "2112")
        cases = (("analyze", (src,)), ("render", (src, recipe)),
                 ("suggest", branch_args), ("vary", branch_args))
        for cmd, args in cases:
            trials = {name: [] for name in builds}
            expected = None
            for repeat in range(repeats + 1):
                order = list(builds)
                if repeat % 2:
                    order.reverse()
                for name in order:
                    output = work / f"{src.stem}-{cmd}-{name}-{repeat}"
                    if cmd == "suggest":
                        with output.open("wb") as proposals:
                            trial = invoke(builds[name], cmd, *args, stdout=proposals)
                    else:
                        trial = invoke(builds[name], cmd, *args, output)
                    trials[name].append(trial)
                    checksum = output_digest(output)
                    if expected is not None and checksum != expected:
                        raise RuntimeError(f"{cmd} output differs at {rate} Hz and {seconds:g} s")
                    expected = checksum
            rows.append(dict(command=cmd, rate=rate, seconds=seconds, output_sha256=expected,
                             builds={name: dict(first=results[0], repeats=results[1:],
                                                median_repeat_ms=median(r["ms"] for r in results[1:]),
                                                median_repeat_sampled_peak_rss_kib=median_rss(results[1:]))
                                     for name, results in trials.items()}))
    return rows


def output_digest(path):
    if path.is_file():
        digest = sha256(path.read_bytes()).hexdigest()
        path.unlink()
        return digest
    # Include the family manifest, every take WAV and every recipe.
    family = sha256()
    for child in sorted(path.iterdir()):
        family.update(child.name.encode("utf-8") + b"\0")
        family.update(sha256(child.read_bytes()).digest())
    shutil.rmtree(path)
    return family.hexdigest()


def median_rss(results):
    samples = [r["sampled_peak_rss_kib"] for r in results if r["sampled_peak_rss_kib"] is not None]
    return median(samples) if samples else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", type=Path, default=ROOT / "target/release/morpheus")
    parser.add_argument("--reference", type=Path, help="compare output with another release binary")
    parser.add_argument("--repeats", type=int, default=5)
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    if platform.system() != "Linux":
        parser.error("peak RSS measurement requires Linux")
    with TemporaryDirectory(prefix="morpheus-measure-") as folder:
        rows = measure(args.binary.resolve(), args.reference.resolve() if args.reference else None,
                       args.repeats, Path(folder))
    print(json.dumps(dict(machine=platform.machine(), platform=platform.system(),
                          kernel=platform.release(), python=platform.python_version(),
                          rss_sampling_interval_ms=2, rows=rows),
                     indent=2))


if __name__ == "__main__":
    main()
