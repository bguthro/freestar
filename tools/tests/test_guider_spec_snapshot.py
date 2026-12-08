"""daemons/guider/spec: the vendored seestar-spec snapshot (CC0, copied, never edited)."""
from pathlib import Path

SPEC = Path(__file__).resolve().parents[2] / "daemons" / "guider" / "spec"


def test_the_guider_spec_snapshot_is_complete_and_pinned():
    rev = (SPEC / "REVISION").read_text()
    assert "cb1c987" in rev and "CC0" in rev
    assert (SPEC / "LICENSE").is_file()
    assert len(list((SPEC / "catalog" / "guider" / "methods").glob("*.yaml"))) == 93
    assert len(list((SPEC / "catalog" / "guider" / "events").glob("*.yaml"))) == 33
    assert (SPEC / "catalog" / "serial-bridge").is_dir()
    assert (SPEC / "catalog" / "common" / "schemas").is_dir()
    for f in ("index.md", "guiding.md", "mount-serial-commands.md", "serial-bridge.md"):
        assert (SPEC / "guider" / f).is_file(), f
    assert (SPEC / "transport" / "ports.md").is_file()
    for f in ("errors.md", "mount-and-motion.md", "session-handshake.md", "events-overview.md"):
        assert (SPEC / "control" / f).is_file(), f
    # the 4400 client-auth step is in control/session-handshake.md and transport/ports.md; auth/ is cloud login
    assert (SPEC / "media" / "image-sockets.md").is_file()
    assert not (SPEC / "auth").exists()
