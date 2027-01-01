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

## Source-bound project v1

A project references one original PCM16 WAV by the SHA-256 of its exact bytes and its decoded geometry. A display name is a label. To relink, explicitly supply a local WAV with identical bytes. Source files, rendered WAVs, spectra and caches are kept outside the project JSON. Projects are bounded at 8 MiB and 1,024 immutable revisions. [Project schema and reducer](PROJECT.md)

`morpheus project` provides these commands. Source and output paths come from the caller.

| Operation | Result |
| --- | --- |
| `init SOURCE PROJECT LABEL [RECIPE]` | Create a source-bound project. An optional portable v1 recipe becomes the root revision. |
| `inspect PROJECT` | Validate the structure and write the project JSON to stdout. |
| `verify PROJECT [SOURCE]` | Report head, generation, project file digest, source digest and whether a WAV was checked. |
| `apply PROJECT COMMAND_JSON NEW_PROJECT [SOURCE]` | Apply one Rust reducer command. Supply the source for generation or relink. |
| `checkout PROJECT REVISION NEW_PROJECT` | Move the head to a known revision. |
| `relink PROJECT SOURCE LABEL NEW_PROJECT` | Verify the source and update its display name. |
| `recipe PROJECT NEW_RECIPE [REVISION]` | Export the head or an explicit revision in portable recipe v1. |
| `render PROJECT SOURCE NEW_WAV [REVISION]` | Verify the original and render the head or an explicit revision. Print a render receipt. |
| `preview PROJECT SOURCE NEW_WAV NEW_PGM` | Render the head and analyze the exported PCM in one process. Print the same receipt. |
| `save PROJECT DESTINATION [EXPECTED_FILE_SHA256]` | Publish a validated snapshot. Omitting the digest requires a new destination. |
| `recover DESTINATION NEW_PROJECT` | Validate and copy the last-known-good sibling file to an unused path. |
| `pack PROJECT SOURCE NEW_DIRECTORY` | Explicitly copy the original WAV as `source.wav` and its verified document as `project.json`. The document is the completion marker. |

A project render receipt adds the revision ID and digest, project version, render operator, and applicable variation operator and seed to the legacy report. The recipe hash covers the renderer's serialization of the selected recipe. The WAV hash covers the exported PCM file. Replay is byte-exact for the tested same-build case. Use the sample and clipping comparison above when comparing across builds, CPU targets or FFT backends.

`save` stages and syncs the new document beside the destination, acquires a per-destination filesystem lock before checking the expected literal file digest, then publishes the prior validated document as `DESTINATION.previous` before replacing the primary. The lock covers comparison and publication and is released when the process exits. Keep the lock sidecar in place for concurrent callers. On Linux, directory entries are synced after publication. An interrupted replacement leaves a valid primary or previous snapshot. If the primary is malformed, an explicit save against its current file digest can repair it without rotating the validated backup. A crash can leave staging files. Never supply audio to this storage operation.

### Studio project requests

Project requests use multipart fields containing project JSON and optional source bytes. `/project/init` initializes a project with the posted WAV and label. `/project/inspect` validates a document in Rust. `/project/open` checks a posted WAV against the project, optionally with a new display label. `/project/apply` forwards one reducer command. The server passes only private, server-generated temporary paths to Rust. When preview data is returned, it uses the same PCM16 and grayscale format as the legacy endpoint.

Manual project downloads contain JSON. The optional IndexedDB store keeps current and previous project snapshots in one browser origin. The WAV is supplied separately after a restart. A change of loopback port changes the browser origin. Keep a downloaded copy for moving projects across origins, browsers or machines.

### Binary project previews

A client that sends `Accept: application/vnd.morpheus.preview-v1` can receive that content type when a successful project response contains a preview. The frame starts with an unsigned little-endian 32-bit metadata byte count, then that many UTF-8 JSON bytes. Each `preview` or `original` object lists `audio_bytes` and `pixel_bytes` in place of the base64 fields. Append the preview WAV and pixels, then the original WAV and pixels when present. The grayscale plane is exactly 960 × 384 bytes. Metadata-only responses and errors remain JSON. The earlier base64 JSON response is available to clients that omit the binary media type.

The service keeps a process-local preview cache by verified source digest, immutable revision digest and engine file identity. Its default budget is 32 MiB, including receipt and container estimates. Set `MORPHEUS_PREVIEW_CACHE_BYTES=0` to disable the cache. A hit reuses the exact prior WAV and spectrum after the Rust reducer validates the project and the service hashes the posted source. `Server-Timing` reports queue, body, engine and encoding stages. `X-Morpheus-Preview-Cache` reports `hit`, `miss` or `disabled` for a cache-eligible request.
