from __future__ import annotations

import hashlib
import json
from dataclasses import asdict, dataclass, field
from pathlib import Path

from .discover import DeviceProfile


@dataclass
class PartitionImage:
    name: str
    source_dev: str
    filename: str
    size_bytes: int
    sha256: str
    partuuid: str
    start_sector: int


@dataclass
class BackupManifest:
    tool_version: str
    created_at: str
    model: str
    arch: str
    sector_size: int
    preamble: PartitionImage | None
    backup_gpt: PartitionImage | None
    partitions: list[PartitionImage] = field(default_factory=list)
    device_files: list[str] = field(default_factory=list)
    acquisition: str = "ssh"  # "ssh" | "usb-loader"

    def to_json(self) -> str:
        return json.dumps(asdict(self), indent=2, sort_keys=True)

    @classmethod
    def from_json(cls, text: str) -> "BackupManifest":
        d = json.loads(text)

        def img(x):
            return PartitionImage(**x) if x is not None else None

        d["preamble"] = img(d.get("preamble"))
        d["backup_gpt"] = img(d.get("backup_gpt"))
        d["partitions"] = [PartitionImage(**p) for p in d.get("partitions", [])]
        d.setdefault("acquisition", "ssh")
        return cls(**d)


def system_partition_names(profile: DeviceProfile) -> list[str]:
    """Default backup set: every partition except the exFAT data partition.

    Selected by stable partition name (partlabel); `label` may be empty.
    """
    return [
        p.partlabel
        for p in profile.partitions
        if p.fstype != "exfat" and p.partlabel.lower() != "seestar"
    ]


def _sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_images(manifest: BackupManifest, bundle_dir) -> list[str]:
    """Return mismatch descriptions (empty list = all images verified)."""
    bundle = Path(bundle_dir)
    images = list(manifest.partitions)
    for extra in (manifest.preamble, manifest.backup_gpt):
        if extra is not None:
            images.append(extra)
    problems: list[str] = []
    for im in images:
        path = bundle / im.filename
        if not path.is_file():
            problems.append(f"{im.filename}: missing")
            continue
        actual = _sha256_file(path)
        if actual != im.sha256:
            problems.append(f"{im.filename}: sha256 mismatch (expected {im.sha256}, got {actual})")
    return problems
