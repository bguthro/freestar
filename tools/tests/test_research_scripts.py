# SPDX-License-Identifier: GPL-3.0-or-later
"""The one-shot research scripts that compare the stock imager's tables with the control catalog, on synthetic inputs.

Nothing here is ZWO code: file names, an ELF built by hand and a stub for the crypto module are enough to pin what each script reports."""
import struct
import subprocess
import sys
from pathlib import Path

RESEARCH = Path(__file__).resolve().parents[1] / "research"


def run(script, *args):
    r = subprocess.run([sys.executable, str(RESEARCH / script), *map(str, args)], capture_output=True, text=True, timeout=60)
    assert r.returncode == 0, r.stderr
    return r.stdout


def catalog(tmp_path, names):
    d = tmp_path / "control"
    (d / "methods").mkdir(parents=True)
    for n in names:
        (d / "methods" / f"{n}.yaml").write_text("x: 1\n")
    return d


def test_handlers_compares_file_static_handler_names_with_the_catalog(tmp_path):
    dec = tmp_path / "dec"
    dec.mkdir()
    for f in (
        "00401000__ZL7set_fooR4JSeqRK4Json.c",  # a handler in the catalog
        "00402000__ZL9only_hereR4JSeqRK4Json.c",  # a handler the catalog lacks
        "00403000__ZL5wrongR4JSeqRK4Json.c",  # the prefix 5 is the length of "wrong"
        "00404000__ZL4badlyR4JSeqX.c",  # the prefix 4 is not the length of "badly" (5): refused
        "00405000_unrelated.c",
    ):
        (dec / f).write_text("")
    cat = catalog(tmp_path, ["set_foo", "catalog_only"])
    out = run("imager_handlers.py", dec, cat)
    assert "handlers 3; catalog 2; in both 1; catalog only 1; handler only 2" in out
    assert "`catalog_only`" in out
    assert "`only_here` @0x00402000" in out and "`wrong` @0x00403000" in out
    assert "badly" not in out


SURFACE_USAGE = """# usage

## control
Unused (no sender found): `popen`, `set_wheel_position`.

## guider
"""


def test_surface_groups_methods_by_subsystem_and_marks_unused_senders(tmp_path):
    cat = catalog(tmp_path, ["set_wheel_position", "scope_park", "iscope_start_stack", "popen", "zzz_unknown", "get_albums"])
    usage = tmp_path / "usage.md"
    usage.write_text(SURFACE_USAGE)
    out = run("imager_surface.py", cat, usage)
    rows = {l.split(" | ")[0].strip("| "): l for l in out.splitlines() if l.startswith("| ") and l.count("|") == 5}
    assert "focus and filter wheel" in rows["set_wheel_position"] and "none found" in rows["set_wheel_position"]
    assert "mount and motion" in rows["scope_park"] and "app or imager" in rows["scope_park"]
    assert "stacking and viewing" in rows["iscope_start_stack"]
    assert "network, power and system" in rows["popen"]
    assert "other" in rows["zzz_unknown"] and "unknown" in rows["zzz_unknown"]
    assert "album and files" in rows["get_albums"]
    assert "| subsystem | methods |" in out


def tiny_elf(names, handlers):
    """A 32-bit ELF with two PT_LOAD segments: code (skipped by the script) and data holding a run of (name pointer, handler) pairs."""
    data_va = 0x1000
    strings, ptrs = b"", []
    for n in names:
        ptrs.append(data_va + len(strings))
        strings += n.encode() + b"\0"
    table_off = len(strings) + (-len(strings) % 8)
    table = b"".join(struct.pack("<2I", p, h) for p, h in zip(ptrs, handlers))
    data = strings.ljust(table_off, b"\0") + table
    phoff, phent = 0x34, 32
    data_off = phoff + 2 * phent
    code = struct.pack("<8I", 1, 0, 0x400000, 0, 0, 0, 5, 0x1000)  # filesz 0: nothing readable here
    seg = struct.pack("<8I", 1, data_off, data_va, 0, len(data), len(data), 6, 0x1000)
    head = bytearray(0x34)
    head[0:4] = b"\x7fELF"
    struct.pack_into("<I", head, 0x1C, phoff)
    struct.pack_into("<HH", head, 0x2A, phent, 2)
    return bytes(head) + code + seg + data, data_va + table_off


def test_regtable_finds_the_name_to_handler_run_and_compares_it_with_the_catalog(tmp_path):
    names = ["set_foo", "get_bar", "do_baz", "extra_one"]
    handlers = [0x401000, 0x401100, 0x401200, 0x401300]
    elf, table_va = tiny_elf(names, handlers)
    (tmp_path / "bin").write_bytes(elf)
    dec = tmp_path / "dec"
    dec.mkdir()
    for h, n in zip(handlers, names):
        (dec / f"{h:08x}_{n}_fn.c").write_text("")
    cat = catalog(tmp_path, ["set_foo", "get_bar", "do_baz", "catalog_gap"])
    out = run("imager_regtable.py", tmp_path / "bin", dec, cat)
    assert f"runs: [('{hex(table_va)}', 4)]" in out
    assert f"largest run {hex(table_va)} 4 entries; catalog 4 in both 3 catalog-only ['catalog_gap'] table-only ['extra_one']" in out
    assert "small table" not in out


def test_regtable_ignores_a_run_shorter_than_three_entries(tmp_path):
    elf, _ = tiny_elf(["set_foo", "get_bar"], [0x401000, 0x401100])
    (tmp_path / "bin").write_bytes(elf)
    dec = tmp_path / "dec"
    dec.mkdir()
    (dec / "00401000_set_foo_fn.c").write_text("")
    (dec / "00401100_get_bar_fn.c").write_text("")
    cat = catalog(tmp_path, ["set_foo"])
    r = subprocess.run([sys.executable, str(RESEARCH / "imager_regtable.py"), str(tmp_path / "bin"), str(dec), str(cat)], capture_output=True, text=True)
    assert "runs: []" in r.stdout, "no run survives, and the script then has no largest table to report"
    assert r.returncode != 0


STUB = '''
class RpcSession:
    def __init__(self, secret):
        assert secret == bytes(range(48))
        self._send, self._recv = "send-key", "recv-key"
        self.n = 0

    def encrypt(self, msg):
        self.n += 1
        return f"{self._send}:{self.n}:{msg}"
'''


def test_rpc1_vectors_prints_three_lines_with_the_device_keys_swapped(tmp_path):
    (tmp_path / "rpc_crypto.py").write_text(STUB)
    out = run("rpc1_vectors.py", tmp_path).splitlines()
    assert out == [
        'send-key:1:{"id":1,"method":"get_device_state"}',
        'send-key:2:{"id":1,"method":"get_device_state"}',
        'recv-key:1:{"id":1,"result":0}',
    ]
