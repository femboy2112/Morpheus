# Codex handoff · Operation Mnemosyne

The studio and CLI now share a source-bound project reducer. A durable project keeps every generated sibling, selected revisions, exact authored recipes and decisions. Importing a portable recipe remains a separate operation. [Project schema](PROJECT.md) · [Recovery and CLI](FORMATS.md#source-bound-project-v1) · [Verification](MNEMOSYNE.md)

## Reproduce the M1 exit

Use the Rust release build, Python 3.10 or newer, Playwright and Chromium. Set `CHROMIUM_PATH` if using an existing install.

```sh
MORPHEUS_BROWSER=1 sh scripts/check.sh
```

In the studio, draw a region on the diagnostic WAV, generate seed 2112 and select take 03. Branch again with seed 2113 and select take 05. Save a project and a browser recovery point. Restart and select an earlier family and its previously unselected take 02. Replay using the moved, unchanged WAV. Check that a same-length altered WAV is rejected. The automated suite compares both branches to their pre-close WAV exports and exercises stale and interrupted saves.

## Next engineering round

1. Finish the low-latency studio path. The current studio cache reuses completed previews, while the exact incremental Rust path serves CLI variation rendering. Measure a persistent Rust worker that keeps the verified decoded source and incremental state for a tab session. Include source upload, queueing, edited-spectrum projection and DOM publication in the latency budget. Use the existing whole-file renderer as the differential oracle. Add a request cancellation acknowledgment and test delayed, reordered and abandoned requests.
2. Add edited spectrum tiles with a conservative analysis halo. Require equality to whole-file projection at both edges, including near the last partial hop. Evaluate binary preview transfer with the same Chromium harness. Record a median and p95 across repeated same-machine runs for a four-second fixture and the 30-second stereo stress case.
3. Connect the additive patch and rational clock to the immutable project model before adding GUI authoring. Keep editable partials, timing residuals, exact source-slice bounds and freeze provenance. The first sampler should map a measured generated transient to an exact frame, change tempo twice, undo, then recover the source position after restarting.
4. Keep Gibson World 2.0 as the native graphical target. Pin a reviewed desktop backend revision after the source-resolution raster and typed input seam can pass the two-generation projection on real X11 and Wayland. Test an audio device path separately from Chromium transport. Keep the headless core standalone and Nous and R420 optional. [Architecture](ARCHITECTURE.md#integration-decisions)

Do numerical comparisons and file hashes before interpreting listening or perceived performance. Keep original bytes and user-cleared material only. Document platform, toolchain, commands, fixtures and failure modes. Preserve branch and review gates and leave publishing a release to a separate decision.
