# Morpheus from first edit to 1.0

## What a musician should be able to finish

Record a short sound, isolate a gesture, invent a second voice by drawing partials, play both in a pattern, audition related takes, return to an earlier idea, and reopen the entire piece on another Linux machine. The musician can explain where any sound came from, edit it and render it offline. Demonstrate this in a clean checkout before calling the instrument 1.0.

M0 and M1 are implemented. The following milestones are ordered by dependency and evidence. They have no scheduled dates. Prefer one working musician-facing operation per change. [Architecture](ARCHITECTURE.md) and [format contracts](FORMATS.md) cover the boundaries.

## M0 · Spectral editing prototype — implemented

- Rust engine, PCM16 import/export, linear-frequency spectrum, feathered gain regions, keyboard and pointer editing, undo/redo, loop and A/B playback.
- Seeded proposals, six-way selection, branching and CLI manifest replay. A portable recipe stores the selected edit. M1 adds source-bound restoration and complete branch history.
- Independent projections, browser-to-CLI comparisons and [raw bootstrap timings](bootstrap-timings.json). Run `sh scripts/check.sh` and [optional browser checks](../CONTRIBUTING.md).

**Baseline scope.** Linux x86_64, Rust 1.101.0, release CLI from engine commit `af240fd`, Python 3.12.16. The four-second 24 kHz stereo fixture took 18.47 ms to render and 29.66 ms to analyze at the median of three repeats. At 30 s, 96 kHz stereo, the medians were 463.08 ms and 904.08 ms. Render used 128 full-duration brushes. These measurements include CLI startup and local file I/O. They exclude browser transfer, playback and device latency. The large case repeats diagnostic bytes at a higher declared sample rate. It stresses throughput, not fidelity. Re-measure on the target laptop before setting a product target.

## M1 · Keep every take — implemented

**Outcome.** A musician can close the studio, return tomorrow, select a previously rejected sibling and obtain the same PCM from the correct source.

1. Add an independent project schema and validators. Preserve the portable v1 recipe. Store source bytes by digest reference, geometry, revision IDs, parent edges, operation parameters, selected tip, variation algorithm and seed. Snapshot every proposed sibling as an exact recipe. Store user labels, acceptance and rejection separately from sound content.
2. Build one Rust reducer for import, add, edit, delete, fork, choose, undo, redo, rename and checkout. Have CLI and studio share it. Make branch switching independent of audition order. Distinguish an unavailable source from corrupted structure.
3. Add inspect, verify, project render and explicit relink operations. Default to a source reference with optional user-initiated portable packaging. Use bounded local paths. Never let an uploaded project supply a host file path to the server.
4. Add Save project, Open project, source matching, a small history view and explicit recovery. Before automatic saves, establish where local audio is allowed to persist. Use staged writes, sync and rename for native persistence, or transactions in an approved browser store. Preserve the previous valid head on interruption.

**Exit.** Restore A → six children → third child → six grandchildren → fifth grandchild after restart. Compare the chosen take and a previously unselected sibling to their pre-close exports. Cover same-length wrong source, source moved, cycles, missing parents, duplicate IDs, unknown operator, missing assets, interrupted writes, a dirty session and an exhausted size budget. An older v1 recipe still renders.

## M2 · Fast, playable previews — in progress

**Depends on** stable revision identities in M1. The engine now shares bounded source transforms within a family and recomputes affected sample windows with exact full-render controls. The studio caches completed previews using verified source and revision identity, negotiates binary transfer, discards canceled results and supports RMS-matched A/B monitoring. Both paths have repeatable latency measurements. [Mnemosyne verification](MNEMOSYNE.md)

- Instrument input-to-render, render-to-display, byte transfer, memory and superseded work. Keep raw measurements for the same cases and representative user-approved sounds.
- Cache decoded PCM and window transforms by source and analysis version. Cache edited tiles by revision. Invalidate the entire overlap halo for affected analysis and synthesis windows. Compare to whole-file renders around both cut edges, including near the end of the clip.
- Give requests generation numbers, cancellation and a hard memory budget. Batch rapid drags. A late result can populate a cache, never replace a newer selection. Investigate binary transfer and a persistent local worker if process or base64 overhead dominates.
- Add gain-matched comparison as an explicit audition option, zoom, pan, precise seek, a selected loop and a labeled channel view. Keep export gain independent of monitoring gain.

**Exit.** On a named target, publish raw timing and memory for cold and warm runs, including the largest supported file. Prove sample agreement for incremental and full renders and zero stale publications in induced reordering tests. For a four-second fixture, try for a warm pointer-release to updated preview p95 below 100 ms on that hardware. Record misses and causes. This is a proposed target.

## M3 · Paint sound into silence — DSP slice implemented

**Depends on** M1. The offline additive renderer supports a standalone signal or a layer over a matching stereo WAV. It keeps explicit frame positions, endpoint frequencies, oscillator phase, pan and ramps in the authored patch. [Additive patch](SYNTHESIS.md)

- Add a procedural source and an additive layer with a declared initial phase per partial, frequency trajectories in Hz, gain, attack/release and stereo pan. Use a defined band limit and phase continuity on seek. Reject impossible or aliased parameter ranges with actionable diagnostics.
- Add strokes on a blank canvas and on an imported recording. Support harmonic stacks, selectable tuning tables and a logarithmic display. Keep original stroke geometry when changing grids. Make erase, attenuate and synthesize distinct actions.
- Expand import via an adapter for 24-bit PCM and float WAV. Document resampling, channel mapping and float export. Expose clipping and optional seeded dither at the final conversion only.

**Exit.** Draw a partial over silence and measure its pitch, duration, envelope and stereo location. A gain brush alone still yields silence. Test glides, near-Nyquist sweeps, long phase runs, sample-rate changes, quiet fades, boundary clicks and off-grid retention. Include a listening comparison with synthetic and user-cleared material.

## M4 · Play a gesture in time — clock implemented

**Depends on** M1 and the sample clock. The versioned clock now maps rational beats across tempo changes to integer sample boundaries and retains exact rounding residuals. The first sampler can use M0 assets. [Rational tempo clock](CLOCK.md)

- Define a tracker with keyboard row entry, patterns, per-lane lengths, rational durations, microtiming, probability seeds, velocity, retrigger, sample offsets and tempo automation. Derive absolute frame boundaries and document tie-breaking.
- Add onset proposals with editable slice boundaries, explicit acceptance and retained timing residuals. Support slice-to-instrument and freeze-to-asset with links back to source revisions.
- Add pattern order, loop regions, simple automation, instrument audition, stem renders, undoable editing and import/export of a documented event list.

**Exit.** Extract an irregular transient, accept it on a row, move the row, change tempo twice, undo and reconstruct exact source positions. Compare scheduled and rendered impulses across loops, tempo boundaries and block sizes. Reject runaway recursion and bound events per render.

## M5 · Compose transformation graphs and evolve them

**Depends on** revision and scheduling semantics. Start with one audio graph type and no arbitrary plugin execution.

- Introduce typed ports, deterministic topology, resource bounds, latency compensation, explicit stereo policies and persistent state for offline graph evaluation. Prioritize trim, spectral group, gain, delay, filter, mixer and output.
- Build granular, time-stretch and phase-vocoder experiments behind versioned operators. Keep transient preservation, phase coupling and perceived quality as distinct tests.
- Expand mutation to timing, envelope, grouping, synthesis and graph parameters. Let artists lock regions, pin pitches, fix peaks and choose mutation depth. Support two-parent combinations with explicit port and provenance checks.
- Record distance in level, timing and timbre separately. Expose duplicates and a skip-all option. Evaluate whether each proposal family gives meaningful choices on held-out recordings.

**Exit.** Render the same graph offline and in varied block sizes, compare aligned impulse responses, test expected noncommutativity, reject incompatible graphs and verify all locked constraints. Recreate a chosen descendant after deleting caches. Human preference requires actual artist choices.

## M6 · Native Linux studio and recording

**Depends on** M2 and a stable state reducer. A read-only Gibson prototype can start after M1.

- Pin a reviewed Gibson World 2.0 desktop revision in an optional adapter. Test software rasterization, keyboard focus, touch targets, device scaling and world-coordinate selection against the current studio. Keep the headless core buildable in isolation.
- Choose one audio-device backend after measuring the libgibson device path and CPAL directly. Support explicit device/rate/buffer selection, monitoring level, panic mute and clean fallback to offline rendering.
- Add armed recording, disk-backed chunks, dropped-frame accounting and interrupted capture recovery. Expose underruns, output latency and device changes. Keep disk, allocation and blocking calls off the callback.

**Exit.** Run a real Linux audio loopback and record sample offset, jitter, underruns, CPU, peak memory and recovery across device loss under load. Save and recover an interrupted take. A headless runner can test a fake device but cannot certify speakers, microphones or a physical X11 desktop.

## M7 · Release a reproducible instrument

- Ship a documented Linux source build, verified binary packaging, default presets of clear provenance, a starter project, format migrations, dependency and license inventory, accessibility checks and a recovery guide.
- Test a fresh install, disconnected use after installation, project transfer to a second machine, offline stems, missing assets and rollback to the last good save. Fuzz project and WAV parsers, reject unexpected payloads and document known limits.
- Record the opening end-to-end scenario and collect independent musician feedback on editing, branching and timing. Publish only after an authorized release decision.

## Optional experiments

**Nous.** Start with local opt-in preference data, transparent features and a fixed random baseline. Split by source and artist session to avoid leakage. Compare blind, level-controlled choices with skip and repeat controls. Distinguish a useful recommender from a model that detects its own loudness changes. Keep artist confirmation and reproducible replay without the model.

**R420.** Send explicit offline jobs with pinned inputs, resource and time limits, scoped capabilities, cancellation and verified output digests. Keep local work intact across failure. Measure end-to-end time including file transfer before choosing remote execution.

**External sound tools.** Explore offline process adapters only after reviewing licensing, deterministic inputs, resource use and failure behavior. No dependency on another application's private format or graphics is required. Optional experiments do not block the core release.
