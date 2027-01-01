"""Process-local, byte-bounded cache of fully rendered project previews."""
from collections import OrderedDict
from hashlib import sha256
import json
from pathlib import Path

MAX_PREVIEW_CACHE_BYTES = 32 * 1024 * 1024


class PreviewCache:
    def __init__(self, limit=MAX_PREVIEW_CACHE_BYTES):
        if not 0 <= limit <= MAX_PREVIEW_CACHE_BYTES:
            raise ValueError("Preview cache must be between 0 and 32 MiB")
        self.limit = limit
        self.bytes = 0
        self.entries = OrderedDict()

    def preview(self, binary: Path, validated_project: str, audio: bytes, render):
        """Use only a project document produced by the current Rust reducer."""
        if not self.limit:
            return render(), "disabled"
        project = json.loads(validated_project)
        source = sha256(audio).hexdigest()
        if source != project["source"]["sha256"]:
            raise ValueError("Source digest mismatch. Relink the exact original WAV")
        revision = project["revisions"][project["head"] - 1]["sha256"]
        binary_stat = binary.stat()
        key = (binary_stat.st_dev, binary_stat.st_ino, binary_stat.st_size,
               binary_stat.st_mtime_ns, project["render_operator"], source, revision)
        if key in self.entries:
            self.entries.move_to_end(key)
            return self.entries[key][0], "hit"

        result = render()
        # The per-entry allowance accounts for the bounded receipt,
        # cache key and container overhead.
        charge = len(result["audio"]) + len(result["pixels"]) + 4096
        if charge <= self.limit:
            while self.bytes + charge > self.limit:
                _, (_, evicted) = self.entries.popitem(last=False)
                self.bytes -= evicted
            self.entries[key] = result, charge
            self.bytes += charge
        return result, "miss"
