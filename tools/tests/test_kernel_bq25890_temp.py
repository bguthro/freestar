"""The bq25890 `temp` patch: the conversion from the thermistor register to whole degrees C, and the driver wiring.

The conversion lives in a header the patch adds, so it is compiled and run here on the host. The expected values were worked out
independently in floating point from the TI datasheet thresholds (73.25 percent = 0 C, 68.25 = 10, 44.75 = 45, 34.375 = 60).
"""
import glob
import pathlib
import re
import subprocess
import textwrap

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]
PATCHES = sorted(glob.glob(str(ROOT / "tools/kernel/patches/0003-*.patch")))
HEADER = "drivers/power/supply/bq25890_temp.h"
DRIVER = "drivers/power/supply/bq25890_charger.c"


def patch_text():
    assert PATCHES, "tools/kernel/patches/0003-*.patch does not exist"
    return pathlib.Path(PATCHES[0]).read_text()


def added_lines(patch, path):
    """The lines a patch adds to `path` (a new file or a hunk), without the leading plus."""
    out, inside = [], False
    for line in patch.splitlines():
        if line.startswith("diff --git"):
            inside = line.endswith("b/" + path)
        elif inside and line.startswith("+") and not line.startswith("+++"):
            out.append(line[1:])
    return out


def compile_and_run(tmp_path, regs):
    header = "\n".join(added_lines(patch_text(), HEADER))
    assert header.strip(), "the patch adds no " + HEADER
    (tmp_path / "bq25890_temp.h").write_text(header + "\n")
    (tmp_path / "t.c").write_text(textwrap.dedent("""
        #include <stdio.h>
        #include <errno.h>
        #include "bq25890_temp.h"
        int main(int argc, char **argv) {
            for (int i = 1; i < argc; i++) {
                int c = 12345, reg = atoi(argv[i]);
                int r = bq25890_tspct_to_celsius(reg, &c);
                printf("%d %d %d\\n", reg, r, c);
            }
            return 0;
        }
    """).replace("#include <errno.h>", "#include <errno.h>\n#include <stdlib.h>"))
    subprocess.run(["cc", "-Wall", "-Werror", "-o", str(tmp_path / "t"), str(tmp_path / "t.c")], check=True)
    res = subprocess.run([str(tmp_path / "t")] + [str(r) for r in regs], check=True, capture_output=True, text=True)
    return {int(a): (int(b), int(c)) for a, b, c in (l.split() for l in res.stdout.splitlines())}


@pytest.mark.parametrize("reg,celsius", [(112, 0), (111, 1), (77, 27), (60, 39), (30, 59), (25, 63), (127, -14)])
def test_register_converts_to_whole_degrees(tmp_path, reg, celsius):
    assert compile_and_run(tmp_path, [reg])[reg] == (0, celsius)


def test_the_reset_value_is_no_reading_and_leaves_the_output_alone(tmp_path):
    assert compile_and_run(tmp_path, [0])[0] == (-1, 12345)


def test_driver_exposes_temp_and_refuses_a_stale_adc():
    patch = patch_text()
    drv = "\n".join(added_lines(patch, DRIVER))
    assert "POWER_SUPPLY_PROP_TEMP," in drv, "temp must be in the property list"
    assert re.search(r"case POWER_SUPPLY_PROP_TEMP:", drv)
    assert "F_CONV_RATE" in drv and "-ENODATA" in drv
    assert '#include "bq25890_temp.h"' in drv
