# Morpheus

**Paint a change into a sound, hear it, then explore six ways to take it further.**

Morpheus is a local, open-source spectral editor for short recordings. Open a WAV or use the built-in stereo sweep. Drag over a sound in the spectrogram to turn it down or bring it forward. Pick **Six variations**, try a few, and choose **Branch again** from the edit you like.

![Morpheus running locally with the third variation selected over a stereo calibration sweep](docs/studio.jpg)

## Start the studio

Use current stable Rust with Cargo, Python 3.10+ and a modern desktop browser. The initial Cargo build downloads the locked crates. The studio has no runtime network dependency beyond loopback.

```sh
git clone https://github.com/femboy2112/Morpheus.git
cd Morpheus
cargo build --release --locked
python3 scripts/studio.py
```

Open **http://127.0.0.1:8765/** on that machine. If the port is busy, add `--port 0` and use the printed URL. A custom Cargo target directory needs `--binary PATH`. Stop the server with Ctrl+C.

1. Start with playback volume low. The diagnostic sweep includes high frequencies. Press Play, then drag across the crossing lines to hear what disappears. The brush starts at −24 dB.
2. **A** plays the original and **B** plays the edit. Click a rectangle to select it. The region controls let you type exact times, frequencies and gains. Undo and redo use Ctrl/Cmd+Z and Ctrl/Cmd+Shift+Z.
3. **Six variations** proposes six cuts based on the current sound. Each numbered button replaces the previous sibling. **Parent** returns to the starting edit. **Branch again** builds a new set from your choice. Playback pauses during renders.
4. **Export WAV** always saves the edited signal. **Save recipe** saves the current regions. Keep your original WAV too. Reload the same WAV before loading its recipe. The browser does not persist sessions or verify source identity yet.

### Current limits

The development build accepts standard RIFF PCM16 WAV, one or two channels, 8–96 kHz, up to 30 seconds and 12 MiB. It edits existing sound. Microphone capture, synthesis on a blank canvas, tracker sequencing, native device monitoring and automatic preference learning are planned. Rendering a change processes the entire clip. A redrawn rectangle can affect nearby audio through the finite analysis window. Boosts can clip. Reduce gain if the peak display warns you.

## Use the same engine from a shell

Run these commands from the checkout after the build. Use new output names for another run.

```sh
mkdir -p renders
bin=target/release/morpheus
"$bin" fixture renders/source.wav
"$bin" analyze renders/source.wav renders/source.pgm
"$bin" render renders/source.wav examples/cut.json renders/edited.wav
"$bin" vary renders/source.wav examples/cut.json 2112 renders/family
"$bin" render renders/source.wav renders/family/take-03.json renders/replay.wav
cmp renders/family/take-03.wav renders/replay.wav
```

`vary` saves six WAVs, their recipes, the parent recipe and a manifest. Use one child's JSON as the next parent with the **same original source**. For recipes alone run `"$bin" suggest renders/source.wav examples/cut.json 2112`. See [formats and reproduction](docs/FORMATS.md).

## Build on it

- [Architecture](docs/ARCHITECTURE.md) explains which representations own information, the signal path, and proposed native, tracker and synthesis adapters.
- [Roadmap](docs/ROADMAP.md) defines milestones, dependencies, tests and release criteria.
- [Codex handoff](docs/CODEX.md) gives the next implementation round and its first acceptance scenario.
- [Contributing and verification](CONTRIBUTING.md) describes the checks, including the optional browser test.

Run `sh scripts/check.sh` with rustfmt and Clippy installed. See [LICENSE](LICENSE) for GPL-3.0-only. The repository includes an original calibration signal generator and a screenshot of its output. No recordings or private services are required.
