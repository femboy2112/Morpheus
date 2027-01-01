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
2. **A** plays the original and **B** plays the edit. **Match A/B level** optionally attenuates the louder view for listening. Click a rectangle to select it. The region controls let you type exact times, frequencies and gains. Undo and redo use Ctrl/Cmd+Z and Ctrl/Cmd+Shift+Z.
3. **Six variations** proposes six cuts based on the current sound. Audition siblings, use **Parent** to return to the starting edit, and use **Branch again** to generate from the current choice. The branch history keeps earlier families and all their siblings. Playback pauses during renders.
4. **Save project** downloads the source-bound revision history. Keep the WAV alongside it. **Open project** shows the saved branch and asks you to relink the exact original bytes when needed. A renamed identical file works. Browser recovery is opt-in and saves project documents on that browser origin.
5. Use **Export WAV** for the edited signal and **Save recipe** for the current portable regions. A recipe can be loaded on a different compatible recording. A project always verifies its source.

### Current limits

The studio accepts standard RIFF PCM16 WAV, one or two channels, 8–96 kHz, up to 30 seconds and 12 MiB. It edits existing sound. Microphone capture, synthesis on a blank canvas, tracker sequencing, native device monitoring and automatic preference learning are planned. Rendering a change processes the entire clip. A redrawn rectangle can affect nearby audio through the finite analysis window. Boosts can clip. Reduce gain if the peak display warns you.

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

`vary` saves six WAVs, their recipes, the parent recipe and a manifest. Use one child's JSON as the next parent with the **same original source**. For recipes alone run `"$bin" suggest renders/source.wav examples/cut.json 2112`. Build a persistent history with the same commands the studio uses internally.

```sh
"$bin" project init renders/source.wav renders/start.morpheus.json "Sweep" examples/cut.json
printf '%s\n' '{"op":"generate","seed":"2112"}' > renders/generate.json
"$bin" project apply renders/start.morpheus.json renders/generate.json renders/family.morpheus.json renders/source.wav
"$bin" project checkout renders/family.morpheus.json 4 renders/take.morpheus.json
"$bin" project render renders/take.morpheus.json renders/source.wav renders/take.wav
"$bin" project pack renders/take.morpheus.json renders/source.wav renders/portable
```

Use `project save` for atomic replacement with a previous valid copy. Use `project recover` to read back that copy into a new file. See [formats and reproduction](docs/FORMATS.md).

The experimental CLI can render an explicit additive patch and map rational musical beats to an exact sample clock.

```sh
"$bin" synth examples/partial-v1.json renders/partials.wav
"$bin" schedule examples/tempo-clock.json
```

See the [additive patch](docs/SYNTHESIS.md), [clock contract](docs/CLOCK.md) and [Mnemosyne verification](docs/MNEMOSYNE.md).

## Build on it

- [Architecture](docs/ARCHITECTURE.md) explains which representations own information, the signal path, and proposed native, tracker and synthesis adapters.
- [Roadmap](docs/ROADMAP.md) defines milestones, dependencies, tests and release criteria.
- [Codex handoff](docs/CODEX.md) records the next engineering round and its first acceptance scenario.
- [Contributing and verification](CONTRIBUTING.md) describes the checks, including the optional browser test.

Run `sh scripts/check.sh` with rustfmt and Clippy installed. See [LICENSE](LICENSE) for GPL-3.0-only. The repository includes an original calibration signal generator and a screenshot of its output. No recordings or private services are required.
