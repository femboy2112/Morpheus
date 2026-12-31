# Codex handoff · Operation Mnemosyne

## Mission

Make it safe for a musician to close the editor after experimenting. Tomorrow they should be able to open the same project, hear their chosen branch, audition the other siblings, and fork an earlier choice while retaining every previous take. Ship a usable end-to-end implementation in Morpheus.

Read [the quick start](../README.md), [architecture](ARCHITECTURE.md), [formats](FORMATS.md), [roadmap](ROADMAP.md) and [checks](../CONTRIBUTING.md). Inspect current Git state, any local instructions and existing changes. The bootstrap engine is at `af240fd` and the first studio at `c33fe72`. Start from current main or the assigned working branch. Preserve subsequent work. Report any differences from this brief.

## Start here

1. Run `sh scripts/check.sh`. Run the browser path when available. Capture the current edited WAV and recipe through the CLI. Confirm that opening a same-length different source is currently a valid **portable recipe** operation and an unsafe default for **project recovery**.
2. Write the missing project test first. Use a generated source, import examples/cut.json, generate six takes with seed 2112, pick take 03, generate again with 2113, choose take 05. Retain the first generation's take 02. Delete caches, restart the process and compare both exports to their original bytes.
3. Build a vertical slice that passes that test. Before broadening scope, make one real browser save, close, reload, choose sibling and export succeed through the same Rust validator.

## Work packages

### A. Project contract and storage

- Design a separately versioned project document and publish fixtures. Keep v1 recipes importable and exportable. Source references contain SHA-256 of the exact bytes, rate, channels and frame count. Display names are untrusted labels. Default to a local reference plus file chooser and a clear link status.
- Represent immutable edit revisions, parents, selected head, sibling groups, generation operator/version/seed, exact candidate values and labels. Store an authored selection separately from the immutable result. A first version can store complete v1 recipes on revisions if the total byte and revision limits are enforced. Document how a future compact form migrates.
- Check sizes, counts, numbers, references, duplicate IDs, reachability and cycles before evaluation. Define deterministic canonicalization or store explicit stable identities with separate integrity checks. Resolve a source by digest, never by filename or geometry alone. A mismatched source needs a new import path and cannot silently rebind history.
- Test an interrupted save and a stale writer. Use atomic replacement with a last-known-good copy for local project storage. Avoid silent retention of user recordings. If browser persistence is opt-in, show status, failure and recovery actions. Keep manual import/export available even if storage is denied.

### B. One command model

- Implement a small reducer in Rust. Give every accepted command a resulting head and every rejection a diagnostic with unchanged prior state. Treat saved project state, view state and cached audio separately. Define the exact semantics for switching siblings, committing a choice, branching from history and undo/redo after divergent edits.
- Expose project inspect, verify, import, checkout and render commands with machine-readable results. Keep the legacy CLI intact. Share the reducer with the studio via a narrow loopback adapter. Continue to reject arbitrary host paths. Keep all rendering against the original asset and guard against stale work.
- Include the selected revision ID, source and output digests, operator versions and clipping report in render receipts. Pin meaningful behavior changes and explain same-build exact replay versus cross-platform differences.

### C. Artist workflow

- Implement Save project, Open project, relink, recover and a compact branch history. Users must still be able to edit a rectangle with a keyboard, compare A/B at the playhead, preview six options and download an ordinary WAV. Clearly distinguish a recipe from a source-bound project.
- Keep controls reachable at a 1366 × 768 laptop viewport and a narrow phone width. Test keyboard focus and the interrupted-action path. Inspect screenshots with actual spectra and at least two generations. No synthetic success notifications.
- Include executable tests for valid restart, previously unselected sibling, changed filename with identical bytes, wrong same-length source, damaged or missing data, malformed project, oversized history, stale request and failed save. Include a negative control that fails if source checking or branching is disabled.

### D. Measure and continue

- Re-run the checks and report actual command output, failing cases and what remains unverified. Update README, format specification and roadmap as code lands. Keep unrelated repos unchanged. Keep credentials, private recordings, toolchains and build outputs out of commits.
- When M1 works, continue into M2 with the largest measured latency source. Run `python3 scripts/measure.py`, instrument the full browser request separately, and compare repeated runs on the same machine. Test cancellation and cache invalidation against full renders. Optimize only with numerical and behavioral controls.
- Leave reviewable commits, an updated handoff and a concise report with the branch, SHA, tests, next reproducible blocker and any real-device checks still needed. Follow the active user's publication permissions. A branch push, a merge and a release are separate actions.
