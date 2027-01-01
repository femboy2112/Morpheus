# Contributing to Morpheus

Use a current stable Rust toolchain with rustfmt and Clippy, plus Python 3.10 or newer. Keep the lockfile. The default build should run on a Linux machine without audio hardware or a window server.

```sh
sh scripts/check.sh
python3 scripts/measure.py
cargo run --release --locked --example measure_incremental
CHROMIUM_PATH=/usr/bin/chromium python3 scripts/measure_studio.py
```

For the optional browser test install Python Playwright and its Chromium in a development environment, then run the following.

```sh
MORPHEUS_BROWSER=1 sh scripts/check.sh
```

Set `CHROMIUM_PATH` to use an existing Chromium executable. With a custom Cargo target directory, pass the built executable as the first argument to individual Python test or measurement scripts. The check script honors `CARGO_TARGET_DIR`.

| Evidence | What it checks |
| --- | --- |
| Rust unit tests | Actual STFT reconstruction including very short inputs, soft edge math, mask limits, stereo behavior, spectrum calibration and malformed input. |
| tests/acceptance.py | External CLI behavior using Python wave I/O and independent sine projections. An 18 dB cut at 2 kHz must measure within 0.2 dB while 5 kHz and times far outside stay within 0.2 dB of unity. Tests include replay, quiet input, saturation and no overwrite. |
| tests/project.py | Two-generation restart, exact replay, source identity, concurrent saves, recovery and hostile projects. |
| tests/studio.py | Allowed routes, request size, host and origin checks, malformed multipart input and suggestion response, project routes and digest-checked preview caching. |
| tests/browser.py | Draw, play, switch A/B, undo and redo, audition siblings, branch, save, replay through the CLI, check two-generation project recovery, stale writers, interrupted writes, keyboard controls and narrow viewports. |
| scripts/measure.py | Linux CLI wall time and sampled peak RSS on the fixture and maximum-duration WAV. Use `--reference PATH` to compare PGM, WAV, proposals and complete variation family digests against another release build. |
| `cargo run --release --locked --example measure_incremental` | In-process full and incremental render timing, sizes of cached transforms and repaired spans, and float sample bit equality. |

The browser test checks transport progression and byte equality. It cannot judge sound quality, timing through speakers or real hardware latency. For a listening check, use audio you control, start quietly, compare at matched perceived levels and document the audio path and the exact action that produced an artifact.

## Change checklist

- Include a minimal reproduction and a test that fails before a fix. For DSP work, include a null or bypass control, a localized edit and an edge case. Measure clipping separately from spectral error.
- Preserve readable old recipes, disclose changes to numerical behavior and include a migration plan for any new format. Keep generated audio and personal paths out of Git.
- UI changes should include narrow and wide captures and keyboard checks. New native paths should report whether they used a mock device or actual hardware.
- For new dependencies, document the reason and license, lock the versions, and keep heavy or system-specific integrations optional. Use original or clearly redistributable assets with provenance.
- Report the commands run, supported environment and known gaps in the pull request. Include a before/after result when claiming lower latency or better audio quality.
