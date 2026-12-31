# Formats and reproduction

## Portable region recipe v1

```json
{
  "version": 1,
  "brushes": [
    {"t0": 0.8, "t1": 3.2, "low_hz": 1800, "high_hz": 7600, "gain_db": -36}
  ]
}
```

A UTF-8 JSON object, up to 64 KiB, with exactly these two keys. Use unique keys. The region array holds 0 to 128 objects. Each has exactly five finite numeric fields with named keys. Preserve array order when saving. Unknown fields and versions fail. Load against the original asset.

| Field | Units and domain |
| --- | --- |
| t0, t1 | Seconds from the start. 0 ≤ t0 < t1 ≤ frames / rate. The validator tolerates 1 ns of end-time roundoff. |
| low_hz, high_hz | Linear Hz. 0 ≤ low_hz < high_hz ≤ rate / 2. |
| gain_db | Amplitude dB from −60 through +12. |

The rectangle includes its edges at frame centers and frequency bins. See [signal path](ARCHITECTURE.md#signal-path-and-its-limits) for feathering and overlap. Summed mask gains are limited before conversion to amplitude. A −60 dB cut is not mathematical silence. The recipe deliberately uses physical coordinates independent of viewport pixels.

A recipe is portable across compatible sources by design. The source is never embedded. A v1 recipe cannot detect that a different recording of the same length was substituted. For archival use, retain the source bytes, recipe bytes, command output and engine commit or binary alongside each other. Browser imports use JSON.parse and exports reserialize the fields. Whitespace and other lexical details can therefore change the recipe file digest.

## CLI contracts

All paths use UTF-8. Supply ordinary files for input and unused names for output. A failure returns a nonzero code with a diagnostic on stderr. Invalid audio or recipe data is checked before opening render output. I/O failure can leave a partial file or family directory. Never infer success from existence alone. See [the quick start](../README.md#use-the-same-engine-from-a-shell).

| Operation | Result |
| --- | --- |
| `fixture OUTPUT` | Four seconds of synthetic stereo sweeps and short noise bursts, 24 kHz PCM16. |
| `analyze SOURCE OUTPUT` | Binary PGM, header `P5\n960 384\n255\n`, then 368,640 one-byte pixels. Time increases rightward, frequency upward from DC to Nyquist. Peak bin magnitude in dBFS maps from −96…0 to 0…255. |
| `render SOURCE RECIPE OUTPUT` | Canonical PCM16 WAV plus one JSON object on stdout. |
| `suggest SOURCE RECIPE SEED` | JSON array of six complete recipes on stdout. No output files. |
| `vary SOURCE RECIPE SEED DIRECTORY` | New directory containing parent.json, take-01 through take-06 as both JSON and WAV, and manifest.json. The manifest is also written to stdout. |

Inputs use RIFF/WAVE, little-endian signed PCM16 (format tag 1), 1–2 channels interleaved by frame, 8,000–96,000 Hz inclusive, at least one frame, up to 30 seconds and 12 MiB. Size, block alignment, byte rate and chunk bounds must agree. No WAVE_FORMAT_EXTENSIBLE, floating point, RF64 or compressed sources. Metadata, markers and ancillary chunks do not survive export.

A render report contains `engine` (package version), `sample_rate`, `channels`, `frames`, `peak` (absolute linear sample peak before conversion), `clipped_samples` (individual channel samples that rounded outside signed 16-bit range), and lowercase hexadecimal `source_sha256`, `recipe_sha256`, `output_sha256` over the respective file bytes. Clipping is reported even if export succeeded. There is no automatic normalization. These hashes support comparison and do not authenticate a sender.

### Replaying a branch

`bright-cuts-v1` accepts a decimal unsigned 64-bit seed. The manifest stores it as a string to avoid browser integer rounding. It records version 1, algorithm, seed, source_sha256, parent_sha256 and a children array. A child contains a basename and its render report. Keep the original source outside the directory. Verify its digest first. Each child includes the entire parent brush sequence plus one new cut. Using the parent's rendered WAV as the new source would apply those regions twice.

First compare the literal files. If a replay differs, record engine commit, lockfile, target, CPU, source and recipe digests, maximum per-channel error, differing sample count and clip count. A platform or FFT backend change can alter rounding. Exact replay is tested within the same build. A seed is useful to regenerate proposals under the same algorithm. Replaying a saved child recipe avoids analysis-dependent selection entirely.

## Local preview protocol

The browser sends multipart form data with one `audio` WAV and one `brushes` JSON array. `POST /process` returns the render report plus base64 `audio` (WAV) and `pixels` (raw grayscale without the PGM header). The server wraps the array as v1, so its recipe digest refers to this temporary serialization. `POST /suggest/{seed}` returns the same array as the CLI. Errors use a non-success HTTP status and an error string. These paths are internal to the same-origin editor. Use the CLI for automation.
