"""The used/unused command table (docs/research/command-usage.md) and the helpers that build it."""
import io
import struct
import zipfile

from research import command_usage as cu


def make_dex(strings):
    """A minimal DEX: 112-byte header, the string_ids array, then each string as ULEB128 length + bytes + NUL."""
    header = bytearray(112)
    off = 112
    ids = bytearray()
    data = bytearray()
    base = off + 4 * len(strings)
    for s in strings:
        ids += struct.pack("<I", base + len(data))
        b = s.encode()
        data += bytes([len(b)]) + b + b"\0"  # strings here are shorter than 128 bytes
    struct.pack_into("<II", header, 56, len(strings), off)
    return bytes(header) + bytes(ids) + bytes(data)


def test_dex_strings_reads_the_string_table():
    assert cu.dex_strings(make_dex(["scope_park", "x", "find_star"])) == {"scope_park", "x", "find_star"}


def test_apk_strings_reads_only_the_dex_members_of_a_zip():
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("classes.dex", make_dex(["loop"]))
        z.writestr("classes2.dex", make_dex(["guide"]))
        z.writestr("assets/notes.txt", "dither")
        z.writestr("lib/arm64-v8a/liba.so", b"scope_goto")
    buf.seek(0)
    assert cu.apk_strings(buf) == {"loop", "guide"}


def test_request_names_finds_names_inside_json_templates_only():
    lines = [
        '{"id":1228,"method":"scope_park"}',
        '[{"method": "get_connected_cameras","id": 261},{"method":"open_camera","params":["%s"],"id":7}]',
        '{"method": "dither", "params": [%d, {"pixels": %g}], "id": 155}',
        "scope_goto",  # a bare string is not a request
        '"method":"',  # a fragment with no name
    ]
    assert cu.request_names(lines) == {"scope_park", "get_connected_cameras", "open_camera", "dither"}


def test_exact_names_requires_the_whole_string():
    assert cu.exact_names(["scope_park", "scope_park_now", "xscope_sync"], {"scope_park", "scope_sync"}) == {"scope_park"}


def test_classify_gives_one_status_per_sender_combination():
    assert cu.classify(imager=True, app=True) == "used by the imager and the app"
    assert cu.classify(imager=True, app=False) == "used by the imager"
    assert cu.classify(imager=False, app=True) == "string in the app"
    assert cu.classify(imager=False, app=False) == "UNUSED: no sender found"


def test_render_lists_each_group_and_its_unused_names_and_states_the_method():
    groups = {"guider": {"loop": (True, True), "get_paused": (False, False), "find_star": (True, False)}}
    md = cu.render(groups, meta={"imager_sha": "00134ab9", "apk": "Seestar_v3.4.1.apk"})
    assert "# Command usage" in md
    assert "| `loop` |" in md and "| `get_paused` |" in md
    assert "1 of 3" in md  # unused count for the group
    assert "00134ab9" in md and "Seestar_v3.4.1.apk" in md
    assert "UNUSED: no sender found" in md
    # the limits of the method are part of the document
    assert "built at run time" in md
