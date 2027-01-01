# Mnemosyne DSP measurements

Both release builds used Rust 1.101.0 on the same Linux x86-64 Cloud VM with a Xeon Platinum 8573C and a four-core CPU quota. The reference was `ce9973c` and the candidate was `05e829e`. The CLI runs include startup, file I/O and exit. The harness alternated build order and retained the first run and five repeats. Peak RSS is the median of the per-process Linux high-water marks sampled every 2 ms. Scheduling and I/O variability are visible in the [raw measurements](mnemosyne-dsp-timings.json).

| Fixture | Command | Reference ms | Candidate ms | Reference KiB | Candidate KiB |
| --- | --- | ---: | ---: | ---: | ---: |
| 4 s, 24 kHz stereo | analyze | 30.71 | 21.78 | 3,484 | 3,776 |
| 4 s, 24 kHz stereo | render | 18.47 | 16.84 | 4,388 | 4,500 |
| 4 s, 24 kHz stereo | suggest | 40.59 | 25.66 | 4,324 | 4,444 |
| 4 s, 24 kHz stereo | vary | 128.75 | 83.40 | 5,268 | 17,284 |
| 30 s, 96 kHz stereo | analyze | 839.78 | 397.00 | 36,352 | 36,548 |
| 30 s, 96 kHz stereo | render | 692.94 | 525.86 | 69,648 | 69,848 |
| 30 s, 96 kHz stereo | suggest | 1,143.30 | 730.51 | 58,896 | 59,068 |
| 30 s, 96 kHz stereo | vary | 3,879.86 | 3,408.50 | 92,256 | 81,184 |

All measurements compared literal output bytes. Both PGM images, both WAV renders, both proposal lists and all fourteen files per variation family agreed with the reference. The 30-second case repeats diagnostic PCM at a higher declared sample rate to stress throughput. Single-file renders use 128 full-duration brushes. Variation runs begin with the checked-in example recipe and generate six candidates using seed 2112.

The spectrum pools peak amplitude across bins and channels before the monotone log and grayscale mapping. The render reuses the computed linear gain across adjacent bins with the same clamped dB. The same-build output check covers proposals too, because their seed selects among the brightest pixels.

## Repairing a local edit

The in-process renderer owns the original PCM. It caches exact full complex analysis windows when the entire cache fits within 32 MiB. The 4-second fixture used 12,517,376 bytes for those transforms and spent 12.04 ms preparing them. The 30-second case recomputed its analysis windows as needed. The cache holds neither a path nor cross-source state.

When a recipe changes, the renderer compares its ordered brush list with the last successful list. It expands the changed time range by one hop for brush feathering, half a window for synthesis overlap and one sample for roundoff. Every contributing window runs in the full render's order. Changing to or from the empty-recipe bypass can change the entire output and triggers a full update.

| Fixture | First incremental render ms | Median full render ms | Median local repair ms | Frames repaired |
| --- | ---: | ---: | ---: | ---: |
| 4 s, 24 kHz stereo | 8.27 | 9.354 | 0.227 | 2,498 of 96,000 |
| 30 s, 96 kHz stereo | 248.84 | 236.024 | 0.459 | 5,378 of 2,880,000 |

Every float sample bit agreed with a full render in twelve repeated near-end edits per fixture. Additional tests cover mono, partial hops, brush insertion and removal, divergent sibling changes, the first and last windows, the empty recipe and invalid edits. The segment timings measure DSP only. The CLI `vary` benefits from the incremental renderer across siblings. A studio cache miss still uses its whole-file preview path.

An independent PCM sine projection measured a requested 18 dB cut at −18.0033607 dB at 2 kHz on both opposite-polarity channels. The 5 kHz tone and the windows outside the cut measured 0 dB change to seven decimal places. The cut had no clipped samples. The +12 dB diagnostic reached a pre-conversion sample peak of 2.6728165 and 9,572 channel samples clipped.

## Reproduce

```sh
git worktree add --detach ../Morpheus-before ce9973c
cargo build --release --locked --manifest-path ../Morpheus-before/Cargo.toml
cargo build --release --locked
python3 scripts/measure.py --reference ../Morpheus-before/target/release/morpheus
cargo run --release --locked --example measure_incremental
python3 tests/acceptance.py target/release/morpheus
```
