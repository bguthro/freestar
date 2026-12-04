from freestar_kernel.configdiff import (Report, compare, config_actions, config_symbol_for, main,
                                       parse_builtin, parse_kallsyms, stock_has_data_symbols,
                                       parse_system_map)

KALLSYMS = """\
c0008000 T stext
c0100000 T do_one_initcall
c0200000 t local_helper
c0300000 D jiffies
c0400000 r __ksymtab_jiffies
c0400010 r __kstrtab_jiffies
00000000 A __crc_jiffies
bf000000 t eaf_open\t[eaf]
bf000100 T eaf_init\t[eaf]
"""

SYSTEM_MAP = """\
c0008000 T stext
c0100000 T do_one_initcall
c0300000 D jiffies
c0500000 T new_feature
c0400000 r __ksymtab_jiffies
c0600000 t .LANCHOR0
"""


def test_kallsyms_parsing_excludes_module_symbols():
    syms = parse_kallsyms(KALLSYMS)
    assert {"stext", "do_one_initcall", "local_helper", "jiffies"} <= syms
    assert "eaf_open" not in syms and "eaf_init" not in syms


def test_system_map_parsing():
    assert {"stext", "new_feature", "jiffies"} <= parse_system_map(SYSTEM_MAP)


def test_builtin_parsing_normalises_paths():
    text = "kernel/fs/exfat/exfat.ko\nkernel/drivers/media/i2c/imx462.ko\n\n"
    assert parse_builtin(text) == {"fs/exfat/exfat", "drivers/media/i2c/imx462"}


def test_builtin_diff():
    r = compare({"a", "b"}, {"b", "c"}, set(), set())
    assert r.missing_builtin == {"a"} and r.extra_builtin == {"c"}


def test_symbol_diff_ignores_noise():
    stock = parse_kallsyms(KALLSYMS)
    ours = parse_system_map(SYSTEM_MAP)
    r = compare(set(), set(), stock, ours)
    assert r.missing_symbols == {"local_helper"}
    assert r.extra_symbols == {"new_feature"}


def test_report_summary_counts():
    r = Report({"a"}, set(), {"x", "y"}, {"z"})
    assert "missing built-ins: 1" in r.summary() and "missing symbols: 2" in r.summary()


def test_cli(tmp_path, capsys):
    (tmp_path / "sb").write_text("kernel/fs/a.ko\nkernel/fs/b.ko\n")
    (tmp_path / "ob").write_text("kernel/fs/b.ko\n")
    (tmp_path / "ks").write_text(KALLSYMS)
    (tmp_path / "map").write_text(SYSTEM_MAP)
    rc = main(["--stock-builtin", str(tmp_path / "sb"), "--stock-kallsyms", str(tmp_path / "ks"),
               "--ours-builtin", str(tmp_path / "ob"), "--ours-map", str(tmp_path / "map")])
    out = capsys.readouterr().out
    assert rc == 0 and "fs/a" in out and "local_helper" in out


MAKEFILE = """\
obj-$(CONFIG_USB_SERIAL_CP210X)\t\t+= cp210x.o
obj-$(CONFIG_VIDEO_ROCKCHIP_CIF) += video_rkcif.o
video_rkcif-objs += dev.o capture.o
obj-$(CONFIG_HID_GENERIC) += hid-generic.o
obj-y += always.o
"""


def test_config_symbol_direct():
    assert config_symbol_for(MAKEFILE, "cp210x") == "USB_SERIAL_CP210X"
    assert config_symbol_for(MAKEFILE, "hid-generic") == "HID_GENERIC"


def test_config_symbol_composite_object():
    assert config_symbol_for(MAKEFILE, "video_rkcif") == "VIDEO_ROCKCHIP_CIF"


def test_config_symbol_unconditional_or_unknown():
    assert config_symbol_for(MAKEFILE, "always") is None
    assert config_symbol_for(MAKEFILE, "nothere") is None


def test_config_actions(tmp_path):
    d = tmp_path / "drivers" / "x"
    d.mkdir(parents=True)
    (d / "Makefile").write_text("obj-$(CONFIG_A) += a.o\nobj-$(CONFIG_B) += b.o\nobj-$(CONFIG_C) += c.o\n")
    acts = config_actions(tmp_path, {"drivers/x/a"}, {"drivers/x/b", "drivers/x/c"}, {"drivers/x/b"})
    assert acts == [("drivers/x/a", "A", "y"), ("drivers/x/b", "B", "m"), ("drivers/x/c", "C", "n")]


def test_system_map_text_only():
    syms = parse_system_map(SYSTEM_MAP, text_only=True)
    assert "new_feature" in syms and "stext" in syms
    assert "jiffies" not in syms  # D (data) excluded


def test_cli_text_only_when_stock_has_no_data_symbols(tmp_path, capsys):
    (tmp_path / "b").write_text("")
    (tmp_path / "ks").write_text("c0008000 T stext\nc0009000 R __start_rodata_ro\n")
    (tmp_path / "map").write_text("c0008000 T stext\nc0300000 D jiffies\n")
    main(["--stock-builtin", str(tmp_path / "b"), "--stock-kallsyms", str(tmp_path / "ks"),
          "--ours-builtin", str(tmp_path / "b"), "--ours-map", str(tmp_path / "map")])
    assert "extra symbols: 0" in capsys.readouterr().out


# --- boot-probe review minors ---------------------------------------------

def test_config_actions_top_level_path(tmp_path):  # M8
    (tmp_path / "Makefile").write_text("obj-$(CONFIG_TOP) += top.o\n")
    assert config_actions(tmp_path, {"top"}, set(), set()) == [("top", "TOP", "y")]


def test_stock_has_data_symbols():  # M8
    assert stock_has_data_symbols("c0300000 D jiffies\n")
    assert not stock_has_data_symbols("c0008000 T stext\nc0009000 R __start_rodata_ro\n")


def test_cli_kallsyms_all_override(tmp_path, capsys):  # M8
    (tmp_path / "b").write_text("")
    (tmp_path / "ks").write_text("c0008000 T stext\n")
    (tmp_path / "map").write_text("c0008000 T stext\nc0300000 D jiffies\n")
    main(["--stock-builtin", str(tmp_path / "b"), "--stock-kallsyms", str(tmp_path / "ks"),
          "--ours-builtin", str(tmp_path / "b"), "--ours-map", str(tmp_path / "map"),
          "--stock-kallsyms-all", "yes"])
    assert "extra symbols: 1" in capsys.readouterr().out
