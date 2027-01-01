# Additive source prototype

The `additive-chirp-v1` operator produces stereo PCM from phase-defined partials on an integer sample clock. It can render a blank canvas or add the same partials to a stereo source with a matching rate and frame count. The partial input and original WAV stay available as independent representations. Save both if you want to edit or reproduce an overlay.

```sh
target/release/morpheus synth examples/partial-v1.json partials.wav
target/release/morpheus fixture source.wav
target/release/morpheus synth examples/partial-v1.json overlay.wav source.wav
```

Open the rendered WAV in the studio to audition it or apply spectral brushes. A WAV stores the resulting PCM. Retain the patch as the editable source for partial geometry.

## Patch v1

UTF-8 JSON up to 64 KiB. Use named objects, unique keys and the fields below. The patch contains `version` (integer 1), `sample_rate` (integer 8,000 through 96,000), `frames` (integer 1 through 30 times the sample rate), and `partials` (array). An empty array yields silence. The array contains at most 128 partials. The sum of all partial durations must be at most 16 million frames.

| Partial field | Meaning |
| --- | --- |
| `start_frame`, `end_frame` | Integer positions in the patch clock. The interval includes the start and excludes the end. |
| `start_hz`, `end_hz` | Positive frequencies at the first and last samples of the partial. Both are at most 45% of sample rate. |
| `phase_turns` | Oscillator phase at the first sample, from 0 inclusive to 1 exclusive. |
| `gain_db` | Amplitude gain between −120 and 0 dB. |
| `attack_frames`, `release_frames` | Lengths of raised-cosine ramps, each at least two frames. The ramps include their zero and unity endpoints and together fit within the partial. |
| `pan` | Linear pan position between −1 (left) and +1 (right). Gains are cosine and sine of `(pan + 1) × π / 4`. |

Frequency interpolates linearly across the sample positions of each partial. For offset `n` in a partial of length `N`, its accumulated phase in turns is `phase_turns + (n / sample_rate) × (start_hz + 0.5 × (end_hz − start_hz) × n / (N − 1))`. Every render uses that absolute offset, so a seek or split range starts with the same phase and envelope as the corresponding whole-file render. Time-limited ramps create sidebands. The frequency ceiling guards the oscillator range and leaves a margin below Nyquist for practical envelopes.

Voices sum in patch order at double precision. An overlay starts the sum with matching stereo input samples. Quantization and saturation happen during normal PCM16 WAV export, which reports the peak and clipped-sample count. The JSON report includes the operator version, SHA-256 of the exact patch and output files, and the source digest for an overlay. Lower patch gain if the mix clips. A spectral brush uses a different operator and cannot create energy from silence.

The Rust tests cover independent tone projection, ramp endpoints, stereo power, zero-crossing estimates for a glide, sample-exact ranged renders across 20 seconds, overlay pass-through, and hostile inputs. The CLI acceptance suite independently checks the exported PCM's glide frequencies, panning and overlay sum against the diagnostic patch. The first release still needs direct partial authoring in the graphical studio, first-class source and stroke provenance in the project, tuning tables, wider WAV import and a listening assessment.
