# Working on Morpheus

Read README.md and the relevant sections of docs/ARCHITECTURE.md and docs/FORMATS.md. The next implementation round is in docs/CODEX.md. Check the active branch and preserve unrelated changes.

- Keep the core independently buildable in a headless Linux checkout. Device, graphics, remote compute and model integrations are optional.
- Preserve original audio. Re-render changes from their source and record any lossy decisions. Keep published v1 recipes compatible.
- Run `sh scripts/check.sh` for Rust, CLI and local-service checks. For studio changes also run the optional browser test described in CONTRIBUTING.md when possible. Report unrun checks and observed failures.
- Add a regression test for fixes and independent numerical checks for DSP changes. Distinguish simulated playback, a real audio device and a listening assessment.
- Use generated diagnostic inputs or explicitly authorized material. Keep personal audio, secrets, local paths and build products out of Git.
