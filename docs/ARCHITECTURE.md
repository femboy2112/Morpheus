# How Morpheus works

## One sound, several ways to edit it

A musician should be able to hear a gesture in a recording, isolate it, place it in a pattern, change the pattern and trace the result back to the recording. Each view must say which information it owns. Undo should work even when reversing a signal operation would be impossible.

The current implementation connects one original WAV, spectral gain regions, preview audio, spectra and a persistent revision tree. The tracker, blank-canvas instrument and device engine remain design targets. [Roadmap](ROADMAP.md) describes the order and evidence required.

## Running system

```text
Browser                             Headless caller
  web/app.js                            |
  draw / audition / compare             |
       | multipart on loopback          |
  scripts/studio.py                     |
  temporary files, one job at a time    |
       +--------------+-----------------+
                      v
                 src/main.rs        command parsing, bounded reads, new outputs
                      |
        src/project.rs ← src/lib.rs   project reducer, recipe and source checks
                   /  |  \
           wav.rs  dsp.rs  variation.rs
              |       |        |
        PCM16 WAV     |     six complete recipes
                      |
             gain mask / spectrum
```

The UI owns tentative rectangles, selection, transport and A/B state. Rust owns persisted navigation, revision and family validation, variation selection, gain math, rendering and signal analysis. Python routes local requests and never receives a shell command from the page. Both CLI and editor analyze the exported PCM when displaying an edit. The browser plays the resulting WAV through its audio element. A device may resample it.

Each edit starts with the same source file. Every rectangle contributes once to a combined gain mask. Repeated quantization would accumulate errors and make undo dependent on how often the musician previewed a sound. The editor keeps the original and preview blobs in memory. Its project document contains bounded immutable recipe snapshots and navigation state. Failed edits preserve the last usable version. Preview stops during a render. The renderer processes the full input, including the unedited sections.

### Signal path and its limits

1. Validate RIFF lengths, padding, sample geometry, rate, channels and duration. Decode to planar f32 by dividing signed PCM by 32768. This retains all PCM16 input values exactly. Ancillary chunks are skipped. The writer emits a new minimal header.
2. Use a periodic Hann window with 2,048 samples and a 512-sample hop. Include every frame whose window overlaps the clip, with zeros outside. For weighting the mask, pin outlying centers to the nearest clip boundary. RustFFT runs complex f64 transforms. At 48 kHz this gives 23.4375 Hz bin spacing, about 42.67 ms of window support and 10.67 ms between centers.
3. Interpret each rectangle as a dB change. At distance d in hops or bins beyond an edge, the feather is x²(3−2x) where x = clamp(1−d, 0, 1). Multiply the two axis weights and the specified dB change. Accumulate band-edge differences, integrate across bins, then constrain the total to [−60, +12] dB. This takes one pass over active brush definitions and bins per frame, independent of painted area.
4. Scale both sides of each conjugate bin pair by the same positive linear factor 10^(dB/20), shared across channels. This preserves each input coefficient's phase during masking. There is no phase recovery from an image. A reanalysis of edited audio can differ from the masked coefficients due to overlap between frames.
5. Inverse transform, apply Hann again, divide by 2048 × 1.5, and overlap-add. The four shifted Hann squares sum to 1.5 since the first and second cosine harmonics cancel over the four shifts. Including boundary windows keeps that identity valid at the first and last sample. Zero brushes bypass STFT. A 0 dB brush exercises the real synthesis path.
6. Measure peak before export. Round and saturate at PCM16 conversion, count affected channel samples and preserve sample count. This is a sample peak, with no true-peak or loudness guarantee. High gain, strong transients and narrow edits need listening checks.

The image pools maxima across bins, overlapping time cells and channels. Stereo cancellation would hide a perfectly audible anti-phase pair in a mono sum. A peak projection retains that energy but loses phase, stereo attribution and fine detail. Never feed its pixels back as though they were the source. Silence remains silent under a gain brush. Drawing energy from scratch will need a synthesis operator with its own oscillator phase state.

### Branches

The parent is rendered to float, analyzed and sampled at pixels within 40 display levels (about 15 dB) of its strongest pixel. Six seeded choices add six different rectangle shapes, one per child. Each new cut is between −9 and −37 dB. An empty display or full recipe returns an explicit error. Similar or identical results are possible on other material. These are proposals for the musician to compare. They carry no preference score.

The legacy CLI can emit a parent plus complete children and hashes. The project reducer appends every generation as a sibling family with its input revision, exact recipes, operator and seed. Checkout moves the working head. Authored labels and decisions are stored outside immutable revisions. A portable recipe preserves the selected revision’s regions. [Project schema and reducer](PROJECT.md)

### Local service boundary

The server serves named assets, a diagnostic WAV, legacy render and suggestion routes, and four project routes. The server binds to 127.0.0.1, checks Host and POST Origin, limits multipart size and processing time, and invokes the configured executable with an argument vector. It ignores source filenames and uses a private temporary directory for each request. Temporary WAVs can touch disk. Normal exit cleans these directories. A crash can leave files behind. The service is designed for a single trusted local user. It provides no authentication for network deployment. Keep it on loopback. Do not tunnel it to a remote worker. A future worker needs a separate protocol.

## Representation ownership

Adopt these boundaries as the implementation grows. Keep the current package until independent consumers justify splitting crates.

| Owner | Durable inputs and output | What the UI can do |
| --- | --- | --- |
| Asset store | Original bytes, SHA-256, codec description, decoded frame extent | Relink after digest check, explicitly import a replacement as a new asset |
| Project | Schema, asset references, immutable revisions, selected tip, branches, authoring coordinates | Append a command, switch tips, undo, redo and fork |
| Score | Patterns, tempo changes, tuning reference, per-event offsets and instrument bindings | Enter tracker rows or accept inferred onsets as a new take |
| Transform graph | Versioned nodes, typed ports, stable IDs, parameter curves and seeds | Edit operations, inspect order, freeze expensive regions |
| Renderer | Validated graph, asset handles, sample-rate policy, block schedule | Request a bounded preview or export, receive provenance and metrics |
| Analysis cache | Source/revision digest, transform settings, channel and resolution | Inspect a waveform, spectrum, onset estimate or feature summary |
| Presentation | Transient selection, zoom, narrow/wide layout, playback position | Produce validated commands in the same units from each front end |

### Coordinate and history rules

- Assign each imported asset its native frame clock. Within a rendered bus, use integer sample positions with a declared rate. Store rational musical beats and explicit tempo segments. Convert absolute boundaries with one versioned rounding rule. Derive each duration from adjacent converted boundaries to prevent accumulated drift. Preserve original beat, sub-row offset and rounding residual across quantization.
- Keep the v1 brush bounds as authored. Moving them onto a snapped frame grid or a logarithmic frequency axis must preserve unsnapped values until the musician accepts a change. A view transform can be many-to-one. A display cell needs the source interval it covers.
- Use a forward revision graph, with a selected parent and immutable operations. Checkout and undo move references. A fork allocates a new revision. A merged result records both parents, explicit operator order and conflict decisions. Bound node count, depth, asset size and evaluation cost before constructing a render plan.
- Derive analysis caches from content and algorithm versions. An edit invalidates descendants only. A request carries a revision ID and generation. Drop stale results at publication. The recoverable project includes all authored information even when every cache is deleted.
- Separate file identity, decoded signal identity, recipe identity and audible similarity. File hashes cover the exact bytes. A new canonical encoding for revision identity requires a version and conformance fixtures. An unchanged seed alone cannot reproduce a take if algorithms or assets change.

### Graph execution and tracker

Start with explicit audio, control and event ports. The first useful graph contains a source, trim, gain, spectral group, mixer and export. Missing inputs, incompatible rates or channel policies and unintended cycles fail with node-local diagnostics. Schedule a DAG in a stable order, allocate buffers before rendering, and compensate known path latencies. Stateful nodes declare reset, warmup, tail length and seek semantics. Later feedback must pass through a delay with explicit bounds.

Keep v1 brush groups fused. Two separately ordered effects can have different results. A spectral cut before saturation and the same cut after saturation are separate graphs. Never reorder nonlinear nodes for caching. Check whole-file against varied block sizes, seek windows and parallel schedules. Version operator behavior if a change would alter an old session.

The tracker schedules note, trigger, parameter and stop events at exact frames. A sample slice, an additive patch or a rendered subgraph can be an instrument. Keep the source, slice bounds, tuning, velocity and row residuals. Onset extraction produces editable proposals with confidence and unmatched events. Rejecting an inferred rhythm must leave the audio unchanged. A line painted into blank space belongs to a synthesis layer with phase-continuous oscillators, band limits, ramps and a defined stereo law.

### Real-time path

First cache and play completed renders. For live native monitoring, move decoding, graph compilation, FFT planning, allocation, file I/O and logging off the callback thread. Preallocate buffers and exchange bounded commands and telemetry through single-producer/single-consumer queues. Use the device frame counter for transport. Swap prepared plans at an agreed boundary, crossfade discontinuities and retire old plans off-thread. On underrun emit bounded silence and count it. On device loss stop cleanly and keep offline export available. Recording needs explicit device choice, an armed indicator, recoverable chunks and a stop path. Benchmark each supported device mode before promising a latency target.

## Integration decisions

**Gibson World 2.0.** The intended native foundation is the semantic world and pre-quantization pixel path described in the draft [Gibson World 2.0 specification](https://github.com/femboy2112/libgibson/blob/ce7ceba0a08674fe9e623f902da5250cfa3d7a4d/docs/GIBSON_WORLD_2_0_SPEC.md). Its draft is an architectural contract. The inspected [libgibson audio module](https://github.com/femboy2112/libgibson/blob/21d84b27d1f7e39e785157447393433b8de018ea/src/audio/mod.rs) exposes planar stereo blocks, sample time and an experimental device backend. Its [world view](https://github.com/femboy2112/libgibson/blob/21d84b27d1f7e39e785157447393433b8de018ea/src/world_view.rs) has explicit coordinate loss. A separate [experimental DesktopWorld implementation](https://github.com/femboy2112/libgibson/blob/87786919b070017e16926c01770632a2ea2b39da/experiments/gibson-world-desktop/src/lib.rs) offers tree, apply and poll hooks. These are two observed revisions. Verify the intended upstream revision and feature set again before pinning.

Build a small adapter that maps the same project reducer actions and selection to a semantic tree, a source-resolution spectrum raster and focusable controls. Poll for finished previews. Preserve the world-space selection if a viewport clips it. Verify numeric entries, dragged selections and CLI recipes agree. Test projection of mono and stereo independently before reusing the stereo block interface. Compare the existing device backend to a thin CPAL adapter on the same hardware. Pick one device owner. A source checkout of Morpheus must remain independently buildable.

**Nous and remote rendering.** An optional process can consume user-approved features and propose bounded recipes. Treat its replies as untrusted data. Validate and audition in the same engine, store proposals and reasons separately from accepted edits, and provide a deterministic no-model path. No audio upload by default. For optional R420 work use explicitly submitted immutable inputs, scoped job credentials, resource limits, cancellation and a digest-checked result. Keep authorization, transport and retries out of the audio engine. Neither integration is wired today.

### Gibson inspection for Mnemosyne

The Amethyst program at `5ce88e7905b2e71edbe0989c736ebd4f2457f8b5` gates a downstream native pin on GW7 qualification. LibGibson `main` at `21d84b27d1f7e39e785157447393433b8de018ea` and the released 1.0.0 tree omit the experimental desktop package. The software layout and raster adapter is present on draft #489 at `7396971dbe20b9532a9cec92c837a99d64136053`. Stacked draft #490 at `27ec1c3d9761af7d5d6dfd1c71321d869fcd9d67` adds view identity and wakeups and reports an X11 witness. The drafts have a software feature using cosmic-text and an optional X11 path using softbuffer and winit. Morpheus verified those refs and package files through a source inspection. Build and accessibility, Wayland, IME and deployment qualification remain open. [Amethyst program](https://github.com/femboy2112/libgibson/blob/5ce88e7905b2e71edbe0989c736ebd4f2457f8b5/docs/design/OPERATION_AMETHYST_GIBSON_WORLD.md) · [Desktop draft](https://github.com/femboy2112/libgibson/pull/489) · [View draft](https://github.com/femboy2112/libgibson/pull/490)
