# SPDX-License-Identifier: GPL-3.0-or-later
"""The bq25890 patch that refreshes the charger state on a read: status must not lag the chip."""
import glob
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[2]


def patch():
    found = sorted(glob.glob(str(ROOT / "tools/kernel/patches/0004-*.patch")))
    assert found, "tools/kernel/patches/0004-*.patch does not exist"
    return pathlib.Path(found[0]).read_text()


def added(text):
    return [line[1:] for line in text.splitlines() if line.startswith("+") and not line.startswith("+++")]


def test_one_helper_re_reads_the_chip_and_the_interrupt_uses_it():
    a = "\n".join(added(patch()))
    assert "static void bq25890_refresh_state(struct bq25890_device *bq)" in a
    assert "bq25890_get_chip_state(bq, &state)" in patch()  # moved from the interrupt handler, so it is context, not added
    assert "bq25890_refresh_state(private);" in a


def test_status_online_and_health_refresh_before_they_read_the_state():
    a = added(patch())
    text = "\n".join(a)
    start = text.index("switch (psp) {")
    block = text[start:text.index("break;\n\tdefault:", start)]
    for prop in ("POWER_SUPPLY_PROP_STATUS", "POWER_SUPPLY_PROP_ONLINE", "POWER_SUPPLY_PROP_HEALTH"):
        assert prop in block, prop
    assert "bq25890_refresh_state(bq);" in block


def test_the_patch_touches_only_the_charger_driver():
    files = [l.split(" b/")[-1] for l in patch().splitlines() if l.startswith("diff --git")]
    assert files == ["drivers/power/supply/bq25890_charger.c"]
