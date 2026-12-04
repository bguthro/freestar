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
    # With --compress: "zstd", and the sha256 of the stored (compressed) file.
    # sha256/size_bytes always describe the raw partition content.
    compression: str | None = None
    stored_sha256: str | None = None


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
    # sha256 of the eMMC CID (never the CID itself): identifies the scope the
    # bundle came from. SSH backups record it; USB bundles and older manifests have None.
    unit_id: str | None = None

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


DATA_PARTITION_LABEL = "seestar"  # exFAT user-images partition (only with --include-data)
SWAP_LABEL = "swap"  # volatile paged-out RAM; recreated at boot, never imaged or restored


def system_partition_names(profile: DeviceProfile) -> list[str]:
    """Default backup set: every partition except the exFAT data partition and swap.

    Selected by stable partition name (partlabel, case-insensitive) so it works
    identically over USB, where `fstype`/`label` from blkid are unavailable.
    Swap holds paged-out RAM — meaningless to back up (its contents differ every
    boot) or restore (restore refuses active swap), and the partition is recreated
    at boot — so it is never imaged. Its geometry is still preserved in the GPT
    captured in `preamble.img`/`backup_gpt.img`.
    """
    return [
        p.partlabel
        for p in profile.partitions
        if p.partlabel.lower() not in (DATA_PARTITION_LABEL, SWAP_LABEL)
    ]


def _sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_images(manifest: BackupManifest, bundle_dir, *, deep: bool = False) -> list[str]:
    """Return mismatch descriptions (empty list = all images verified).

    A compressed image is checked against its stored_sha256 (no decompression).
    With deep=True it is also decompressed and checked against the raw sha256
    and size."""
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
        if im.compression is None:
            actual = _sha256_file(path)
            if actual != im.sha256:
                problems.append(f"{im.filename}: sha256 mismatch (expected {im.sha256}, got {actual})")
            continue
        if im.compression != "zstd":
            problems.append(f"{im.filename}: unknown compression {im.compression!r}")
            continue
        actual = _sha256_file(path)
        if actual != im.stored_sha256:
            problems.append(f"{im.filename}: sha256 mismatch (expected {im.stored_sha256}, got {actual})")
            continue
        if deep:
            from .compress import CompressError, _hash_decompressed
            try:
                sha, size = _hash_decompressed(path)
            except CompressError as e:
                problems.append(str(e))
                continue
            if sha != im.sha256 or size != im.size_bytes:
                problems.append(f"{im.filename}: decompressed content mismatch (expected "
                                f"{im.size_bytes} bytes {im.sha256}, got {size} bytes {sha})")
    return problems
