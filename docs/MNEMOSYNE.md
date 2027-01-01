# Operation Mnemosyne verification

## Reopening a real project

The cross-process test imports the cut recipe, generates seed 2112, selects take 03, generates seed 2113 and selects take 05. After a process restart and source rename, both the selected grandchild and the earlier unselected sibling produce the same WAV bytes. The test also renders the selected recipe via the original CLI and reads the preceding project snapshot from the save sidecar.

Chromium exercised drag-to-paint, keyboard region editing, playback progression, RMS-matched A/B with byte-unchanged export, two variation generations, checkout, project download, browser recovery and WAV export. It closed and reopened both Chromium and the Python service. It rejected a different WAV of the same length, accepted identical bytes under a different filename, and recovered both branches byte for byte. The laptop screenshot at 1366 × 768 and the phone screenshot at 390 px contain real spectrogram pixels and two generations. The test also checks 768 and 320 px for horizontal overflow.

Failure checks include a canceled dirty-session replacement, simulated IndexedDB transaction abort, stale-tab writes, damaged recovery data, simultaneous CLI save writers, injected interruption after staging and before primary publication, project size/revision bounds and malformed WAV and project data. A separate test delays a completed Rust preview until after cancellation and a newer edit, then verifies the project revision, PCM URL and painted spectrum stay on the newer edit.

## Benchmarks

[CLI and DSP report](PERFORMANCE.md) · [Raw studio samples](mnemosyne-studio-timings.json)

Chromium 156, Debian 13 x86-64 Cloud VM, Intel Xeon Platinum 8573C, viewport 1366 × 768. A trial measures from a pointer event to the second animation frame after the updated preview enables export. The first trial is reported separately. The five repeats include whole new edits or a mix of first visits and cache hits for siblings. The p95 is the largest of five repeats in these short runs.

| Fixture and operation | Encoding | First ms | Repeat median ms | Repeat p95 ms | Last body bytes |
| --- | --- | ---: | ---: | ---: | ---: |
| 4 s edit | JSON | 114.3 | 99.6 | 116.2 | 1,008,646 |
| 4 s edit | Binary | 144.8 | 117.1 | 168.5 | 757,773 |
| 4 s sibling audition | JSON | 108.1 | 110.2 | 178.8 | 1,015,120 |
| 4 s sibling audition | Binary | 132.7 | 125.3 | 132.8 | 764,247 |
| 30 s edit | JSON | 1,489.5 | 1,490.1 | 1,576.1 | 15,856,701 |
| 30 s edit | Binary | 1,333.9 | 1,194.2 | 1,426.0 | 11,893,830 |

The binary response removed about 25% of the body bytes and lowered median edit latency by about 20% on the large fixture in this run. The 4-second edit was slower with binary in this sample. The 100 ms warm p95 target remains open. The exact incremental DSP kernel took 0.227 ms for small local edits and 0.459 ms at the largest size in the separate kernel benchmark. Studio cache misses still do full-file rendering and spectrum projection, and each request posts the complete source. That gap is the next integration target.

## Offline synthesis and sample clock

The additive test patch renders a gliding partial with controlled phase, cosine ramps and equal-power stereo. Independent PCM zero-crossing measurements were 467.488 Hz and 650.817 Hz against expected frequencies of 467.496 Hz and 650.833 Hz. Overlay agreed to one PCM16 LSB with separately quantized addition and reported zero clipped samples. The clock test retains authored rational beats across two tempo changes and tests exact half-frame rounding. The example maps 1/7 beat to frame 1714 with residual +2/7 and maps the two tempo changes to frames 9000 and 19080.

Synthesis patch authoring and tracker scheduling are CLI groundwork. The project document holds spectral recipe history. The next step is to connect editable partials and source-slice events to that history with versioned provenance.

## Commands and boundaries

```sh
MORPHEUS_BROWSER=1 CHROMIUM_PATH=/usr/bin/chromium sh scripts/check.sh
python3 scripts/measure.py --reference ../Morpheus-before/target/release/morpheus
cargo run --release --locked --example measure_incremental
CHROMIUM_PATH=/usr/bin/chromium python3 scripts/measure_studio.py --compare-json-preview
```

Browser playback progression was measured using its media element. Physical listening, input and output device latency, and microphone/device-loss recovery were unverified. The Gibson World 2.0 seam was source-reviewed against its draft desktop package and qualification plan. See the [integration findings](ARCHITECTURE.md#gibson-inspection-for-mnemosyne).
