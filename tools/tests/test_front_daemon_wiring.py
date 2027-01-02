# SPDX-License-Identifier: GPL-3.0-or-later
"""How freestar-front is built, installed, started and put in front of TCP 4700
(docs/superpowers/specs/2026-12-10-front-daemon-design.md)."""
import os
import re
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "front"
OS = REPO / "os"
UNIT = OS / "overlay" / "etc" / "systemd" / "system" / "freestar-front.service"
REDIRECT = OS / "overlay" / "usr" / "lib" / "freestar" / "front-redirect.sh"
RULE = "PREROUTING ! -i lo -p tcp --dport 4700 -j REDIRECT --to-ports 4705"


def active(t):
    return "\n".join(l for l in t.splitlines() if not l.lstrip().startswith("#"))


def code(path):
    text = path.read_text().split("#[cfg(test)]")[0]
    return "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))


def test_the_crate_fetches_from_the_registry_and_is_locked():
    cfg = (CRATE / ".cargo" / "config.toml").read_text()
    assert "vendored-sources" not in cfg and not (CRATE / "vendor").exists()
    assert 'linker = "arm-linux-gnueabihf-gcc"' in cfg
    assert (CRATE / "Cargo.lock").is_file()
    assert "1.94.1" in (CRATE / "rust-toolchain.toml").read_text()


def test_release_profile_aborts_on_panic_and_the_crate_is_gpl():
    t = (CRATE / "Cargo.toml").read_text()
    assert 'panic = "abort"' in t and 'license = "GPL-3.0-or-later"' in t
    assert 'freestar-sdnotify = { path = "../sdnotify" }' in t
    assert 'seestar-crypto = { path = "../seestar-crypto" }' in t


def test_ready_is_sent_after_the_listener_is_bound():
    m = code(CRATE / "src" / "main.rs")
    assert "freestar_sdnotify::ready();" in m
    assert m.index("freestar_sdnotify::ready();") > m.index("let listener = match result")
    assert m.index("freestar_sdnotify::ready();") > m.index("TcpListener::bind(addr)")
    assert 'PathBuf::from("/home/pi/freestar/front.json")' in m


def test_unit_is_notify_unprivileged_and_restarts():
    t = active(UNIT.read_text())
    for line in ("Type=notify", "NotifyAccess=main", "User=pi", "NoNewPrivileges=yes", "ProtectSystem=full",
                 "Restart=always", "RestartSec=2", "StartLimitIntervalSec=0",
                 "ExecStart=/usr/lib/freestar/freestar-front --metrics 127.0.0.1:9481"):
        assert re.search(rf"^{re.escape(line)}$", t, re.M), line
    assert re.search(r"^After=.*freestar-stock-world\.service", t, re.M)
    # a fresh image has no front.json: the unit must stay inactive rather than restart forever
    assert re.search(r"^ConditionPathExists=/home/pi/freestar/front\.json$", t, re.M)
    assert re.search(r"^WantedBy=multi-user\.target$", t, re.M)
    assert re.search(r"^LogRateLimitIntervalSec=\d+s$", t, re.M) and re.search(r"^LogRateLimitBurst=\d+$", t, re.M)
    for forbidden in ("AmbientCapabilities", "CapabilityBoundingSet", "User=root", "ExecStartPre"):
        assert forbidden not in t, forbidden


def test_the_redirect_lives_in_the_root_hooks_so_it_never_outlives_the_daemon():
    t = active(UNIT.read_text())
    assert re.search(r"^ExecStartPost=\+/usr/lib/freestar/front-redirect\.sh add$", t, re.M)
    assert re.search(r"^ExecStopPost=\+/usr/lib/freestar/front-redirect\.sh del$", t, re.M)
    # nothing else in the unit runs as root
    assert len(re.findall(r"^Exec\w*=\+", t, re.M)) == 2


def test_the_redirect_script_uses_iptables_legacy_and_spares_loopback():
    t = active(REDIRECT.read_text())
    assert REDIRECT.read_text().startswith("#!/bin/sh\n")
    assert "SPDX-License-Identifier: GPL-3.0-or-later" in REDIRECT.read_text()
    assert re.search(r"^set -u$", t, re.M)
    assert "iptables-legacy" in t and "! -i lo" in t and "--to-ports 4705" in t and "--dport 4700" in t
    assert "nft" not in t.replace("iptables-legacy", "")
    assert RULE in t
    assert "-C" in t and "-A" in t and "-D" in t
    assert os.access(REDIRECT, os.X_OK)
    assert "iptables" in (OS / "packages.txt").read_text()


def test_the_binary_is_cross_built_locked_installed_and_the_unit_enabled():
    b = (OS / "build.sh").read_text()
    i = b.index("cd /daemons/front")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--target armv7-unknown-linux-gnueabihf"):
        assert flag in cargo, flag
    assert "--offline" not in cargo
    assert re.search(r"install -m 0755 /build/rust-front/armv7-unknown-linux-gnueabihf/release/freestar-front\s*\\?\s*\"\$1\"/usr/lib/freestar/freestar-front", b)
    assert "freestar-front.service" in b.split("systemctl enable")[1].split("'")[0]
    # the overlay's scripts get their mode in the image, whatever the checkout did
    assert 'chmod 0755 "$1"/usr/lib/freestar/*.sh' in b


def test_no_private_key_or_front_config_is_committed():
    files = subprocess.run(["git", "ls-files"], cwd=REPO, capture_output=True, text=True, check=True).stdout.split("\n")
    for f in files:
        p = Path(f)
        if p.suffix == ".pem":  # only the throwaway test keys
            assert p.parent.name == "testdata" and p.name.startswith("signed-test-key"), f
        assert p.name != "front.json", f


def test_no_log_line_formats_a_request_or_reply_body():
    for name in ("main.rs", "net.rs", "session.rs"):
        c = code(CRATE / "src" / name)
        for call in re.finditer(r"(eprintln!|warn_once)\s*\((.*?)\)\s*;", c, re.S):
            args = call.group(2)
            for var in ("line", "text", "plain"):
                assert not re.search(rf"\{{{var}\b|[,(]\s*&?{var}\b", args), (name, args)


def test_the_readmes_document_the_front_and_its_rollback():
    r = (CRATE / "README.md").read_text()
    for word in ("listen_port", "upstream", "public_key", "max_clients", "systemctl stop freestar-front", "4705",
                 "/home/pi/freestar/front.json"):
        assert word in r, word
    assert "left open on purpose" in r
    d = (REPO / "daemons" / "README.md").read_text()
    assert "front/README.md" in d and "4700" in d


FAKE_IPTABLES = """#!/bin/sh
# a fake iptables-legacy: the nat rules are lines in $RULES; every call is logged to $CALLS. Every call must wait for
# the xtables lock (-w <seconds>), as the real one otherwise fails at once while another caller holds it.
echo "$*" >> "$CALLS"
[ "$1" = -w ] && [ "$2" -gt 0 ] 2>/dev/null || { echo "fake iptables-legacy: no -w <seconds>" >&2; exit 2; }
shift 2
op=$3; shift 3; rule="$*"
case "$op" in
  -C) [ "${FAIL_DEL:-}" = lock ] && exit 4  # the lock was never released
      grep -qxF -- "$rule" "$RULES" ;;
  -A) [ -n "${FAIL_ADD:-}" ] && exit 1; echo "$rule" >> "$RULES" ;;
  -D) [ -n "${FAIL_DEL:-}" ] && exit 4  # the lock was never released
      grep -qxF -- "$rule" "$RULES" || exit 1
      awk -v r="$rule" 'd || $0 != r { print; next } { d = 1 }' "$RULES" > "$RULES.new" && mv "$RULES.new" "$RULES" ;;
esac
"""


def redirect(tmp_path, op, **extra):
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir(exist_ok=True)
    fake = bin_dir / "iptables-legacy"
    fake.write_text(FAKE_IPTABLES)
    fake.chmod(0o755)
    rules = tmp_path / "rules"
    rules.touch()
    env = {"PATH": f"{bin_dir}:/usr/bin:/bin", "RULES": str(rules), "CALLS": str(tmp_path / "calls"), **extra}
    p = subprocess.run(["sh", str(REDIRECT), op], env=env, capture_output=True, text=True, timeout=10)
    return p, [l for l in rules.read_text().splitlines() if l]


def test_add_puts_the_rule_in_once_however_often_it_runs(tmp_path):
    for _ in range(3):
        p, rules = redirect(tmp_path, "add")
        assert p.returncode == 0, p.stderr
    assert rules == [RULE]
    calls = (tmp_path / "calls").read_text().splitlines()
    assert "-w 5 -t nat -C " + RULE in calls
    assert all(c.startswith("-w 5 ") for c in calls), calls


def test_del_removes_every_copy_and_exits_0_when_there_is_none(tmp_path):
    (tmp_path / "rules").write_text(f"{RULE}\nPREROUTING -p udp --dport 4720 -j ACCEPT\n{RULE}\n")
    p, rules = redirect(tmp_path, "del")
    assert p.returncode == 0 and rules == ["PREROUTING -p udp --dport 4720 -j ACCEPT"] and p.stderr == ""
    p, rules = redirect(tmp_path, "del")
    assert p.returncode == 0 and p.stderr == ""
    calls = (tmp_path / "calls").read_text().splitlines()
    assert calls and all(c.startswith("-w 5 ") for c in calls), calls


def test_a_del_that_leaves_the_rule_warns_and_still_exits_0(tmp_path):
    # FAIL_DEL=d: only -D fails, so the check sees the rule; FAIL_DEL=lock: the lock fails the check too, which is
    # warned about as unconfirmed rather than taken as gone
    for mode, words in (("d", "still in place"), ("lock", "could not confirm")):
        (tmp_path / "rules").write_text(f"{RULE}\n")
        p, rules = redirect(tmp_path, "del", FAIL_DEL=mode)
        assert p.returncode == 0 and rules == [RULE], mode
        assert "front-redirect:" in p.stderr and words in p.stderr, (mode, p.stderr)


def test_a_failed_add_or_a_bad_argument_never_fails_the_service(tmp_path):
    p, rules = redirect(tmp_path, "add", FAIL_ADD="1")
    assert p.returncode == 0 and rules == [] and "stays direct" in p.stderr
    p, _ = redirect(tmp_path, "bogus")
    assert p.returncode == 0 and "usage" in p.stderr
