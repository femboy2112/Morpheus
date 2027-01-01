"""Cross-process project recovery and hostile-input checks using a generated WAV."""

import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile


BIN = Path(sys.argv[1]).resolve()
EXAMPLE = Path(__file__).resolve().parents[1] / "examples/cut.json"


def run(*args, succeeds=True):
    result = subprocess.run(
        [BIN, *map(str, args)], capture_output=True, text=True, timeout=20
    )
    assert (result.returncode == 0) == succeeds, (args, result.stdout, result.stderr)
    return result


def project(*args, succeeds=True):
    return run("project", *args, succeeds=succeeds)


def read(path):
    return json.loads(path.read_bytes())


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main(directory):
    original = directory / "original.wav"
    moved = directory / "renamed.wav"
    wrong = directory / "same-length.wav"
    first = directory / "root.morpheus.json"
    request = directory / "command.json"

    run("fixture", original)
    original_bytes = original.read_bytes()
    wrong.write_bytes(original_bytes[:-1] + bytes([original_bytes[-1] ^ 1]))
    run("render", wrong, EXAMPLE, directory / "portable-on-other-source.wav")
    project("init", original, first, "Diagnostic sweep", EXAMPLE)

    def apply(state, name, op, **fields):
        request.write_text(json.dumps({"op": op, **fields}))
        result = directory / f"{name}.json"
        project("apply", state, request, result, original)
        return result

    generation_one = apply(first, "generation-one", "generate", seed="2112")
    first_children = read(generation_one)["groups"][0]["children"]
    third = apply(generation_one, "third", "choose", revision=first_children[2])
    generation_two = apply(third, "generation-two", "generate", seed="2113")
    second_children = read(generation_two)["groups"][1]["children"]
    chosen = apply(generation_two, "chosen", "choose", revision=second_children[4])
    old_sibling = first_children[1]
    new_head = second_children[4]
    assert read(chosen)["head"] == new_head
    assert len(read(chosen)["revisions"]) >= 13

    expected = {}
    for revision in (old_sibling, new_head):
        output = directory / f"before-{revision}.wav"
        receipt = json.loads(project("render", chosen, original, output, revision).stdout)
        assert receipt["revision"] == revision
        assert receipt["source_sha256"] == sha(original)
        assert receipt["output_sha256"] == sha(output)
        assert receipt["render_operator"]
        assert "clipped_samples" in receipt
        expected[revision] = output.read_bytes()
    assert expected[old_sibling] != expected[new_head], "branching negative control"

    # A new CLI process reads only the durable document and moved source.
    live = directory / "live.morpheus.json"
    project("save", third, live)
    time_one = sha(live)
    project("save", chosen, live, time_one)
    assert read(live)["head"] == new_head
    before_failed_save = live.read_bytes()
    project("save", third, live, time_one, succeeds=False)
    assert live.read_bytes() == before_failed_save

    stalled = directory / "stalled.json"
    project("save", third, stalled)
    stalled_sha = sha(stalled)
    stalled.with_name(stalled.name + ".previous").mkdir()
    project("save", chosen, stalled, stalled_sha, succeeds=False)
    assert sha(stalled) == stalled_sha

    concurrent = directory / "concurrent.json"
    project("save", third, concurrent)
    concurrent_sha = sha(concurrent)
    writers = [
        subprocess.Popen(
            [BIN, "project", "save", candidate, concurrent, concurrent_sha],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        for candidate in (chosen, generation_two)
    ]
    for writer in writers:
        writer.communicate(timeout=20)
    assert sorted(writer.returncode for writer in writers) == [0, 1]
    assert concurrent.read_bytes() in (chosen.read_bytes(), generation_two.read_bytes())

    original.rename(moved)
    project("verify", live)
    project("verify", live, original, succeeds=False)
    project("verify", live, wrong, succeeds=False)
    project("verify", live, moved)
    relinked = directory / "relinked.json"
    project("relink", live, moved, moved.name, relinked)
    for revision, before in expected.items():
        output = directory / f"after-{revision}.wav"
        project("render", relinked, moved, output, revision)
        assert output.read_bytes() == before

    historical = directory / "historical.json"
    project("checkout", relinked, old_sibling, historical)
    output = directory / "explicit-head.wav"
    project("render", historical, moved, output)
    assert output.read_bytes() == expected[old_sibling]
    recovered = directory / "recovered.json"
    project("recover", live, recovered)
    assert recovered.read_bytes() == third.read_bytes()
    live.write_bytes(b'{"version":1,"head":')
    project("inspect", live, succeeds=False)
    project("save", relinked, live, sha(live))
    assert read(live)["head"] == new_head
    previous = directory / "recovered-again.json"
    project("recover", live, previous)
    assert previous.read_bytes() == recovered.read_bytes()

    bad = directory / "bad.json"
    rejected_wav = directory / "must-not-write.wav"
    structural_attacks = (
        lambda value: value.update(head=999_999),
        lambda value: value["groups"][0].update(children=[old_sibling] * 6),
        lambda value: value["groups"][0].update(operator="unknown-v9"),
        lambda value: value["revisions"][1].update(parent=999_999),
        lambda value: value["revisions"][1].update(parent=value["revisions"][1]["id"]),
        lambda value: value["revisions"][1].update(id=value["revisions"][0]["id"]),
        lambda value: value["revisions"][1]["recipe"]["brushes"][0].update(gain_db=31),
        lambda value: value["revisions"].extend(value["revisions"] * 1024),
    )
    for attack in structural_attacks:
        forged = read(live)
        attack(forged)
        bad.write_text(json.dumps(forged))
        project("inspect", bad, succeeds=False)
        project("render", bad, moved, rejected_wav, succeeds=False)
        assert not rejected_wav.exists()

    bad.write_bytes(b" " * (8 * 1024 * 1024 + 1))
    project("inspect", bad, succeeds=False)
    bundle = directory / "portable-project"
    project("pack", relinked, moved, bundle)
    assert (bundle / "source.wav").read_bytes() == original_bytes
    project("verify", bundle / "project.json", bundle / "source.wav")
    project("pack", relinked, moved, bundle, succeeds=False)
    portable = directory / "selected-recipe.json"
    project("recipe", historical, portable)
    restored = directory / "portable-replay.wav"
    run("render", moved, portable, restored)
    assert restored.read_bytes() == expected[old_sibling]
    print("project: two-generation restart, exact sibling PCM, CAS/backup and hostile input passed")


with tempfile.TemporaryDirectory(prefix="morpheus-project-test-") as work:
    main(Path(work))
