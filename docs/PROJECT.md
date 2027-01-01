# Source-bound project v1

A project file stores one source reference, every saved recipe revision, every proposed family and the artist's current selection. The audio source remains a separate WAV. Keep its exact bytes when you move the project. A filename is only a display label.

## Document

The document is UTF-8 JSON. Use named objects, unique keys and the types below. Unknown keys and unknown versions are errors. A file can contain at most 8 MiB, 1,024 revisions and 170 variation groups. A name or label is nonblank UTF-8, at most 256 bytes, with no control characters.

| Field | Contents |
| --- | --- |
| `version` | Integer `1`. Independent of the portable recipe version. |
| `render_operator` | String `spectral-mask-v1`. This names the v1 mask, synthesis and export behavior. |
| `source` | Object with `sha256` (64 lowercase hexadecimal characters over the literal WAV bytes), `sample_rate`, `channels`, `frames` (integers), and `display_name`. Geometry must be valid PCM16 WAV geometry and is checked against the original during relink or render. |
| `head` | Integer ID of the selected revision. |
| `generation` | Integer command counter from 0 through 2⁵³−1, starting at 0. |
| `revisions` | Nonempty array of immutable revision objects in ID order, numbered contiguously from 1. Each has `id`, `parent` (integer ID or null), `kind`, `recipe` and `sha256`. |
| `groups` | Array of variation families sorted by first child ID. Each has `parent`, `operator`, `seed` and `children`. |
| `undo`, `redo` | Arrays of existing revision IDs, oldest first and next target last. They have at most 1,024 entries combined. |
| `annotations` | Array in revision ID order with exactly one object per revision. Each stores `revision` (integer ID), `label` and `decision` (`unreviewed`, `accepted` or `rejected`). |

The first revision has kind `import` and a null parent. Later revisions have one strictly smaller parent ID. This guarantees that every revision reaches the import root and that no cycles exist. Kinds are `import` (initial recipe), `edit` (replacement recipe), `variation` (generated take), and `fork` (exact copy of the selected ancestor's recipe). A larger future schema can add merges with explicit parent order and operation semantics.

Every revision stores a complete portable recipe v1, validated using the project's source extent. A valid portable recipe can be imported with a different compatible recording to start a separate project. Changing the display label and moving a WAV do not change its exact-byte identity. Labels, authored decisions and head changes leave existing revision IDs and digests intact.

In a family, `operator` is `bright-cuts-v1`, and `seed` is a string containing a canonical decimal unsigned 64-bit integer. Use `"0"` for zero and no leading zeros for other values. The `children` field lists six consecutive IDs in take order, with each revision of kind `variation` and an edge to the given parent. Each take contains its parent's complete brush sequence and one additional cut in the operator's gain range. Every variation belongs to one family. Families use their first child ID as a stable key. Saved takes render from the stored parameters using the original WAV, regardless of the outcome of future proposal generation.

## Command behavior

A successful command returns a new project and increments its generation. A failed command leaves the previous document intact. Source bytes are required for `generate` and `relink`. The renderer requires them to verify identity and geometry independently of the project.

| Command `op` | Arguments and effect |
| --- | --- |
| `edit` | A `recipe` object. Append a snapshot as a child of the head and select it. An equal recipe keeps the current revision. |
| `add_brush` | A `brush` object. Append a brush to the head recipe. |
| `edit_brush` | Zero-based `index` and `brush`. Replace one brush at that index. |
| `delete_brush` | Zero-based `index`. Remove one brush from the head recipe. |
| `generate` | A `seed` string and optional `parent` revision ID. Absent or null selects the current head as parent. Append six candidates as one new family. The selected head and its traversal stay in place. |
| `checkout` | A `revision` ID. Select the revision. |
| `choose` | A `revision` ID. Select the revision and mark it `accepted`. Each other decision stays available for explicit editing. |
| `undo`, `redo` | No arguments. Move the current head to the other stack and pop the requested stack. An empty stack yields an error. |
| `rename` | A `revision` ID and `label` string. Edit the annotation without navigating. |
| `decision` | A `revision` ID and a `decision` string. Edit the annotation without navigating. |
| `fork` | A `revision` ID. Append a distinct child with the named ancestor's recipe and select it. Undo returns to the head before the fork command. |
| `relink` | A `display_name` string. After verifying the supplied WAV, change its label. |

Appends and ordinary checkout push the old head onto undo and clear redo. Switching between takes within the same family replaces the current audition and clears redo, so the order of auditioning consecutive siblings adds no undo steps. Checking out the current head leaves both stacks alone. After 1,024 undo entries the oldest traversal entry is dropped. Revisions and families remain in the document through checkout, undo, redo and divergent edits. The document uses separate limits for retained snapshots and traversal.

## Revision identity and integrity

The integer revision ID is local to a project. Its separate SHA-256 covers the content and ancestry, including which source and generation produced it. Neither an ID nor its digest authenticates the author. The digest catches changes to immutable computational data; mutable selections and labels have their own validation and are included when a file's literal bytes are hashed for stale-writer detection.

Hash each byte sequence below in order, without JSON syntax or spaces. The only separators are the zero bytes shown explicitly. Integers and IEEE-754 binary64 values are little-endian.

1. The ASCII bytes of `morpheus-revision-v1` followed by one zero byte.
2. The 64 ASCII characters of the source digest, then sample rate, channel count and frame count as three unsigned 32-bit integers.
3. Revision ID and parent ID as unsigned 32-bit integers. Encode a null parent as zero. For a real parent, append the 64 ASCII characters of its verified revision digest.
4. One kind byte, numbered `0` for import, `1` for edit, `2` for variation, and `3` for fork.
5. For a variation only, append the ASCII operator name, a zero byte, the ASCII canonical seed, a zero byte, and the zero-based take index as one byte.
6. Recipe version and brush count as unsigned 32-bit integers. For each brush in order append its five binary64 values in the order `t0`, `t1`, `low_hz`, `high_hz`, `gain_db`. Canonicalize either spelling of zero to positive zero.

A new compact storage form can reconstruct the full v1 recipe from snapshots and deltas before computing the same revision digest. A format change affecting recipes, coordinates, parent meaning or operator behavior needs a declared migration or a different digest encoding. It must never silently recompute old proposals against a changed engine. Exact output bytes are a same-build expectation. Compare sample error and clipping when moving between FFT implementations or targets.

## Conformance fixture

[`examples/project-v1.json`](../examples/project-v1.json) includes an import, edit and fork with hand-sized PCM and known revision digests. This Python command creates its exact source beside the checkout. Use a fresh output name.

```sh
python3 -c 'from pathlib import Path; Path("conformance.wav").open("xb").write(bytes.fromhex("524946462c00000057415645666d74201000000001000100401f0000803e00000200100064617461080000000000004000c0ff7f"))'
target/release/morpheus project verify examples/project-v1.json conformance.wav
target/release/morpheus project render examples/project-v1.json conformance.wav conformance-render.wav
```

The Rust genealogy regression and CLI restart test exercise two generations from the separate diagnostic sweep. Their manifests compare a selected grandchild and a previously unselected sibling to the bytes rendered before restarting.
