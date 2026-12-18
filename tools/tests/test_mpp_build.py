# SPDX-License-Identifier: GPL-3.0-or-later
"""How Rockchip MPP is fetched and built for the hardware H.264 encoder (docs/superpowers/plans/2026-12-18-hardware-encoder.md, Task 1).
The source is pinned and hash-checked, and no decoder is compiled: the DMCA notice names 12 files, all under mpp/codec/dec/."""
import re
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
MPP = REPO / "os" / "mpp"
CHECK = MPP / "check-objects.sh"


def check(lines):
    return subprocess.run(["sh", str(CHECK), "/dev/stdin"], input="\n".join(lines) + "\n", capture_output=True, text=True)


def test_a_list_of_encoder_objects_passes():
    r = check(["mpp/codec/enc/h264/CMakeFiles/codec_h264e.dir/h264e_api_v2.c.o", "osal/CMakeFiles/osal.dir/mpp_mem.c.o"])
    assert r.returncode == 0, r.stderr


def test_the_shared_decode_helper_is_allowed_it_is_not_in_the_notice_and_the_core_needs_it():
    r = check(["mpp/codec/dec/common/CMakeFiles/dec_common.dir/mpp_dec_cfg.c.o"])
    assert r.returncode == 0, r.stderr


def test_any_object_under_the_decoders_fails_the_check_and_is_named():
    r = check(["mpp/codec/enc/h264/h264e_api_v2.c.o", "mpp/codec/dec/h265/CMakeFiles/codec_h265d.dir/h265d_ps.c.o"])
    assert r.returncode != 0
    assert "h265d_ps.c.o" in r.stderr


def test_the_pin_is_a_full_commit_and_a_tarball_hash():
    env = dict(re.findall(r"^(\w+)=(\S+)$", (MPP / "pin.env").read_text(), re.M))
    assert re.fullmatch(r"[0-9a-f]{40}", env["MPP_COMMIT"])
    assert re.fullmatch(r"[0-9a-f]{64}", env["MPP_SHA256"])
    assert env["MPP_REPO"].startswith("https://")


def test_the_build_turns_every_decoder_off_and_keeps_h264_encoding():
    s = (MPP / "build-mpp.sh").read_text()
    for d in ("AVSD", "AVS2D", "H263D", "H264D", "H265D", "MPEG2D", "MPEG4D", "VP8D", "VP9D", "JPEGD", "AV1D"):
        assert f"-DENABLE_{d}=OFF" in s, d
    assert "-DENABLE_H264E=ON" in s
    assert "check-objects.sh" in s and "sha256sum -c" in s


def mpp_block():
    b = (REPO / "os" / "build.sh").read_text()
    i = b.index("# Rockchip MPP")
    return b[i:b.index("\n      fi\n", i)]


def test_the_image_gets_the_library_its_licences_and_the_object_list_when_it_was_built():
    blk = mpp_block()
    assert "if [ -f /opt/mpp-armhf/lib/librockchip_mpp.so.0 ]" in blk
    for want in ("/usr/lib/freestar/librockchip_mpp.so.0", "librockchip_mpp.so.1", "Apache-2.0", "MIT", "objects.txt", "/os/mpp/NOTICE"):
        assert want in blk, want
    assert "strip" in blk


def test_the_added_build_lines_have_no_apostrophe_the_script_is_passed_quoted_to_mmdebstrap():
    assert "'" not in mpp_block()


def test_the_notice_says_what_was_built_and_what_was_left_out():
    n = (MPP / "NOTICE").read_text()
    for want in ("Apache-2.0", "decoder", "HermanChen/mpp", "codec/dec"):
        assert want in n, want


def test_the_camera_crate_links_mpp_only_when_the_library_was_built():
    b = (REPO / "os" / "build.sh").read_text()
    i = b.index("cd /daemons/camera")
    j = b.rindex("if [ -f /opt/mpp-armhf/lib/librockchip_mpp.so ]", 0, i)
    assert 'mpp_features="--features mpp"' in b[j:i] and "export FREESTAR_MPP_DIR=/opt/mpp-armhf" in b[j:i]
    assert "$mpp_features" in b[i:i + 300] and "--locked" in b[i:i + 300]
    assert "'" not in b[j:i]


def test_a_build_that_fails_its_check_leaves_no_library_for_the_image_to_ship():
    # the Dockerfile falls back to an empty directory; build.sh ships whatever library it finds there, so the fallback must delete it first
    docker = (REPO / "os" / "Dockerfile").read_text()
    line = next(l for l in docker.splitlines() if "build-mpp.sh" in l and l.startswith("RUN"))
    assert "rm -rf /opt/mpp-armhf" in line, line
    assert line.index("rm -rf /opt/mpp-armhf") < line.index("mkdir -p /opt/mpp-armhf"), line
