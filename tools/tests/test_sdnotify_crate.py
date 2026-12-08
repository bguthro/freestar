"""The one copy of sd_notify READY=1 that every Type=notify daemon shares (daemons/sdnotify)."""
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DAEMONS = ROOT / "daemons"
USERS = ("updater", "fileserver", "discovery", "image-filer")


def test_the_shared_crate_holds_the_notify_protocol_text_once():
    lib = (DAEMONS / "sdnotify" / "src" / "lib.rs").read_text()
    assert "READY=1" in lib and "NOTIFY_SOCKET" in lib
    for d in USERS:
        main = (DAEMONS / d / "src" / "main.rs").read_text()
        assert "NOTIFY_SOCKET" not in main and "READY=1" not in main, d


def test_every_daemon_depends_on_it_by_path_and_the_build_can_see_it():
    for d in USERS:
        toml = (DAEMONS / d / "Cargo.toml").read_text()
        assert 'freestar-sdnotify = { path = "../sdnotify" }' in toml, d
        lock = (DAEMONS / d / "Cargo.lock").read_text()
        assert 'name = "freestar-sdnotify"' in lock, d
    # os/build.sh mounts the whole daemons/ directory, so a sibling crate is reachable from every build
    assert '"$here/../daemons":/daemons' in (ROOT / "os" / "build.sh").read_text()


def test_every_daemon_crate_ignores_its_build_directory():
    for crate in sorted(p.parent for p in DAEMONS.glob("*/Cargo.toml")):
        ignore = crate / ".gitignore"
        assert ignore.is_file() and "target/" in ignore.read_text().split(), crate.name
