"""Exercise the installed CLI using only Python's standard library.

Run python3 tests/acceptance.py [path-to-morpheus]. Temporary test inputs
are synthesized calibration signals. No particular FFT implementation,
hop size, project source file, or third-party audio package is required.
"""

import hashlib
import json
import math
from pathlib import Path
import re
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
import wave


BIN = (Path(sys.argv[1]) if len(sys.argv) > 1
       else Path(__file__).resolve().parents[1] / "target/debug/morpheus").resolve()
RATE = 16000
BRUSH = dict(t0=0.625, t1=1.375, low_hz=1500, high_hz=2500, gain_db=-18)


def signal(frame, hz, amplitude=6000):
    return round(amplitude * math.sin(math.tau * hz * frame / RATE))


def write_wav(path, pcm, channels=1, rate=RATE, bits=16):
    with wave.open(str(path), "wb") as stream:
        stream.setnchannels(channels)
        stream.setsampwidth(bits // 8)
        stream.setframerate(rate)
        stream.writeframes(pcm)


def encode(samples):
    return struct.pack(f"<{len(samples)}h", *samples)


def amplitude(samples, hz, start):
    """Project a quarter second onto a sinusoid over whole periods."""
    block = samples[start:start + RATE // 4]
    return (2 / len(block)) * math.fsum(
        x * math.sin(math.tau * hz * i / RATE) for i, x in enumerate(block)
    )


class Acceptance(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.src = self.root / "original file.wav"
        self.dst = self.root / "result.wav"
        self.recipe = self.root / "edits.json"
        self.pgm = self.root / "analysis.pgm"

    def cli(self, *args, ok=True):
        result = subprocess.run([str(BIN), *map(str, args)], cwd=self.root,
                                capture_output=True, text=True, timeout=30)
        log = f"{args}: {result.stdout!r} {result.stderr!r}"
        if ok:
            self.assertEqual(result.returncode, 0, log)
        else:
            self.assertGreater(result.returncode, 0, log)
            self.assertNotIn("panicked", result.stderr, log)
        return result.stdout

    def render(self, brushes, channels, frames, rate=RATE):
        self.recipe.write_text(json.dumps(dict(version=1, brushes=brushes)))
        before = self.src.read_bytes()
        stats = json.loads(self.cli("render", self.src, self.recipe, self.dst))
        self.assertEqual(self.src.read_bytes(), before)
        self.assertEqual((stats["sample_rate"], stats["channels"], stats["frames"]),
                         (rate, channels, frames))
        with wave.open(str(self.dst), "rb") as stream:
            self.assertEqual((stream.getframerate(), stream.getnchannels(),
                              stream.getnframes(), stream.getsampwidth()),
                             (rate, channels, frames, 2))
            samples = struct.unpack(f"<{channels * frames}h", stream.readframes(frames))
        return stats, samples

    def test_bypass_preserves_extrema_and_last_partial_frame(self):
        samples = [-32768, 32767, -1, 0, 1] + [0] * 2156 + [12345]
        write_wav(self.src, encode(samples), rate=8000)
        stats, actual = self.render([], 1, len(samples), rate=8000)
        self.assertEqual(tuple(samples), actual)
        self.assertEqual(stats["clipped_samples"], 0)

    def test_stereo_time_frequency_selectivity(self):
        # Deliberately opposite phase at 2 kHz. A mono fold would lose it.
        left = [signal(i, 2000) + signal(i, 5000) for i in range(2 * RATE)]
        right = [-signal(i, 2000) + signal(i, 5000, 3000) for i in range(2 * RATE)]
        write_wav(self.src, encode([s for pair in zip(left, right) for s in pair]), 2)
        stats, result = self.render([BRUSH], 2, len(left))
        self.assertEqual(stats["clipped_samples"], 0)
        for channel, original in enumerate((left, right)):
            for start in (RATE // 4, RATE * 7 // 8, RATE * 3 // 2):
                for hz in (2000, 5000):
                    with self.subTest(channel=channel, frame=start, hz=hz):
                        ratio = (amplitude(result[channel::2], hz, start)
                                 / amplitude(original, hz, start))
                        self.assertGreater(ratio, 0, "polarity reversed")
                        inside = start == RATE * 7 // 8 and hz == 2000
                        self.assertAlmostEqual(20 * math.log10(ratio),
                                               -18 if inside else 0, delta=0.2)

    def test_boost_reports_actual_saturation(self):
        samples = [signal(i, 2000, 22000) for i in range(2 * RATE)]
        write_wav(self.src, encode(samples))
        stats, actual = self.render([dict(BRUSH, gain_db=12)], 1, len(samples))
        self.assertGreater(stats["peak"], 1.0)
        self.assertGreater(stats["clipped_samples"], 0)
        self.assertIn(32767, actual)
        self.assertIn(-32768, actual)

    def test_pgm_axes_and_stereo_energy(self):
        pcm = []
        for i in range(2 * RATE):
            v = signal(i, 2000 if i < RATE else 5000)
            pcm.extend((v, -v))
        write_wav(self.src, encode(pcm), 2)
        self.cli("analyze", self.src, self.pgm)
        pgm = self.pgm.read_bytes()
        header = re.match(rb"P5\s+960\s+384\s+255\s", pgm)
        self.assertIsNotNone(header)
        pixels = pgm[header.end():]
        self.assertEqual(len(pixels), 960 * 384)
        for x, hz in [(240, 2000), (720, 5000)]:
            column = pixels[x::960]
            self.assertGreater(max(column), min(column))
            self.assertAlmostEqual(column.index(max(column)),
                                   383 * (1 - hz / (RATE / 2)), delta=3)

    def test_bad_recipes_leave_no_output(self):
        write_wav(self.src, encode([0] * (2 * RATE)))
        cases = [
            "[]", "[1,[]]", '{"version":1,"brushes":[[0,1,10,200,-4]]}', "{", '{"version":2,"brushes":[]}',
            '{"version":1,"brushes":[],"unknown":1}',
            json.dumps(dict(version=1, brushes=[BRUSH] * 129)),
            json.dumps(dict(version=1, brushes=[BRUSH])).replace("-18", "1e999"),
        ]
        for change in (dict(t0=-1), dict(t1=2.01), dict(t1=BRUSH["t0"]),
                       dict(low_hz=-1), dict(high_hz=8001), dict(high_hz=1499),
                       dict(gain_db=-61), dict(gain_db=13), dict(gain=1)):
            cases.append(json.dumps(dict(version=1, brushes=[dict(BRUSH, **change)])))
        for case in cases:
            with self.subTest(recipe=case[:160]):
                self.recipe.write_text(case)
                self.cli("render", self.src, self.recipe, self.dst, ok=False)
                self.assertFalse(self.dst.exists())

    def test_bad_audio_leaves_no_output(self):
        self.recipe.write_text('{"version":1,"brushes":[]}')
        for kwargs in [dict(bits=8), dict(channels=3), dict(rate=4000),
                       dict(rate=192000), dict(rate=8000), None]:
            with self.subTest(wav=kwargs):
                if kwargs is None:
                    self.src.write_bytes(b"RIFF")
                else:
                    size = 2 * (30 * 8000 + 1) if kwargs == dict(rate=8000) else 60
                    write_wav(self.src, bytes(size), **kwargs)
                self.cli("render", self.src, self.recipe, self.dst, ok=False)
                self.assertFalse(self.dst.exists())

    def test_six_variations_replay_and_lineage(self):
        def digest(path):
            return hashlib.sha256(path.read_bytes()).hexdigest()

        self.cli("fixture", self.src)
        self.recipe.write_text(json.dumps(dict(version=1, brushes=[BRUSH])))
        base = (self.src, self.recipe, 2112)
        folder = self.root / "family"
        suggestions = json.loads(self.cli("suggest", *base))
        self.assertEqual(len(suggestions), 6)
        self.assertEqual(suggestions, json.loads(self.cli("suggest", *base)))
        self.assertNotEqual(suggestions, json.loads(self.cli("suggest", *base[:2], 2113)))
        manifest = json.loads(self.cli("vary", *base, folder))
        self.assertEqual(manifest, json.loads((folder / "manifest.json").read_text()))
        self.assertEqual(manifest["parent_sha256"], digest(self.recipe))
        self.assertEqual(manifest["source_sha256"], digest(self.src))
        self.assertEqual(digest(self.recipe), digest(folder / "parent.json"))
        self.assertEqual(len(manifest["children"]), 6)
        hashes = set()
        for item, expected in zip(manifest["children"], suggestions):
            name = item["name"]
            edit = folder / (name + ".json")
            take = folder / (name + ".wav")
            stats = item["render"]
            self.assertEqual(expected, json.loads(edit.read_text()))
            self.assertEqual(expected["brushes"][:-1], [BRUSH])
            self.assertEqual(stats["recipe_sha256"], digest(edit))
            self.assertEqual(stats["output_sha256"], digest(take))
            repeat = self.root / (name + ".wav")
            replay = json.loads(self.cli("render", self.src, edit, repeat))
            self.assertEqual(stats, replay)
            self.assertEqual(take.read_bytes(), repeat.read_bytes())
            hashes.add(digest(take))
        self.assertEqual(len(hashes), 6, "diagnostic takes should differ")
        self.cli("vary", *base, folder, ok=False)

    def test_additive_source_glide_and_overlay(self):
        patch = Path(__file__).resolve().parents[1] / "examples/partial-v1.json"
        overlay_path = self.root / "overlay.wav"
        rate, frames = 24000, 96000

        def read_pcm(path):
            with wave.open(str(path), "rb") as stream:
                self.assertEqual((stream.getframerate(), stream.getnchannels(),
                                  stream.getnframes(), stream.getsampwidth()),
                                 (rate, 2, frames, 2))
                return struct.unpack(f"<{2 * frames}h", stream.readframes(frames))

        def crossing_frequency(samples, start, end):
            crossings = []
            for frame in range(start, end - 1):
                a, b = samples[frame:frame + 2]
                if a < 0 <= b:
                    crossings.append(frame - a / (b - a))
            self.assertGreater(len(crossings), 2)
            return rate * (len(crossings) - 1) / (crossings[-1] - crossings[0])

        stats = json.loads(self.cli("synth", patch, self.dst))
        self.assertEqual(stats["operator"], "additive-chirp-v1")
        self.assertIsNone(stats["source_sha256"])
        self.assertEqual(stats["clipped_samples"], 0)
        self.assertEqual(stats["patch_sha256"], hashlib.sha256(patch.read_bytes()).hexdigest())
        self.assertEqual(stats["output_sha256"], hashlib.sha256(self.dst.read_bytes()).hexdigest())
        signal = read_pcm(self.dst)
        left, right = signal[::2], signal[1::2]
        for channel in (left, right):
            self.assertFalse(any(channel[:6000] + channel[85500:]))
            self.assertTrue(any(channel[6000:85500]))
        for bounds, expected in [((8000, 10000), 467.50), ((27000, 31000), 650.83)]:
            self.assertAlmostEqual(crossing_frequency(left, *bounds), expected, delta=0.05)
        ratio = math.sqrt(sum(s * s for s in right[8000:10000])
                          / sum(s * s for s in left[8000:10000]))
        self.assertAlmostEqual(ratio, math.tan(0.35 * math.pi / 4), delta=0.0001)

        self.cli("fixture", self.src)
        source_bytes = self.src.read_bytes()
        stats = json.loads(self.cli("synth", patch, overlay_path, self.src))
        self.assertEqual(self.src.read_bytes(), source_bytes)
        self.assertEqual(stats["source_sha256"], hashlib.sha256(source_bytes).hexdigest())
        self.assertEqual(stats["clipped_samples"], 0)
        # One LSB allows for summing rounded PCM here instead of floats.
        error = max(abs(orig + voice - mixed) for orig, voice, mixed in
                    zip(read_pcm(self.src), signal, read_pcm(overlay_path)))
        self.assertLessEqual(error, 1)

        malformed = json.loads(patch.read_bytes())
        malformed["partials"][0]["end_hz"] = rate / 2
        self.recipe.write_text(json.dumps(malformed))
        bad_wav = self.root / "must-not-exist.wav"
        self.cli("synth", self.recipe, bad_wav, ok=False)
        self.assertFalse(bad_wav.exists())

    def test_refuse_empty_or_full_search(self):
        write_wav(self.src, encode([0] * (2 * RATE)))
        for count in [0, 128]:
            self.recipe.write_text(json.dumps(dict(version=1, brushes=[BRUSH] * count)))
            self.cli("suggest", self.src, self.recipe, 2112, ok=False)

    def test_no_clobber(self):
        write_wav(self.src, encode([123] * RATE))
        self.recipe.write_text('{"version":1,"brushes":[]}')
        self.dst.write_bytes(b"existing result")
        self.pgm.write_bytes(b"existing image")
        for dest in (self.src, self.dst, self.pgm):
            before = dest.read_bytes()
            if dest == self.pgm:
                self.cli("analyze", self.src, dest, ok=False)
            else:
                self.cli("render", self.src, self.recipe, dest, ok=False)
            self.assertEqual(dest.read_bytes(), before)


if __name__ == "__main__":
    if len(sys.argv) > 2 or not BIN.is_file():
        sys.exit(f"Usage: python3 tests/acceptance.py [path-to-morpheus] (tried {BIN})")
    unittest.main(argv=sys.argv[:1], verbosity=2)
