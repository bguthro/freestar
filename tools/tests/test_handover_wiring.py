# SPDX-License-Identifier: GPL-3.0-or-later
"""How the camera hand-over is wired into the image (docs/superpowers/specs/2026-12-14-switch-over-design.md): the view daemon as a
service behind the 4800 redirect, the front's route file, and (later tasks) the switch itself."""
import os
import re
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"
SYSTEMD = OS / "overlay" / "etc" / "systemd" / "system"
LIB = OS / "overlay" / "usr" / "lib" / "freestar"
VIEWD = SYSTEMD / "freestar-viewd.service"
REDIRECT = LIB / "view-redirect.sh"
RULE = "PREROUTING ! -i lo -p tcp --dport 4800 -j REDIRECT --to-ports 4810"


def active(t):
    return "\n".join(l for l in t.splitlines() if not l.lstrip().startswith("#"))


def test_the_view_service_follows_the_camera_and_is_started_only_by_the_hand_over():
    t = active(VIEWD.read_text())
    assert re.search(r"^Requires=freestar-camerad\.service$", t, re.M)
    assert re.search(r"^After=.*freestar-camerad\.service.*freestar-stackd\.service", t, re.M)
    assert re.search(r"^ExecStart=/usr/lib/freestar/freestar-viewd --listen 127\.0\.0\.1:4810$", t, re.M)
    assert re.search(r"^Restart=on-failure$", t, re.M)
    # no install section: only the hand-over starts it, as with the stack daemon
    assert "[Install]" not in t and "WantedBy" not in t


def test_the_4800_redirect_lives_in_the_root_hooks_so_it_never_outlives_the_daemon():
    t = active(VIEWD.read_text())
    assert re.search(r"^ExecStartPost=\+/usr/lib/freestar/view-redirect\.sh add$", t, re.M)
    assert re.search(r"^ExecStopPost=\+/usr/lib/freestar/view-redirect\.sh del$", t, re.M)
    assert len(re.findall(r"^Exec\w*=\+", t, re.M)) == 2


def test_the_redirect_script_spares_loopback_and_is_executable():
    text = REDIRECT.read_text()
    t = active(text)
    assert text.startswith("#!/bin/sh\n") and "SPDX-License-Identifier: GPL-3.0-or-later" in text
    assert re.search(r"^set -u$", t, re.M)
    assert "iptables-legacy" in t and "! -i lo" in t and RULE in t and "-w 5" in t
    assert os.access(REDIRECT, os.X_OK)


def test_the_image_installs_the_route_file_where_the_front_looks():
    b = (OS / "build.sh").read_text()
    assert re.search(r"install -D -m 0644 /daemons/front/stack-routes\.json\s*\\?\s*\"\$1\"/usr/share/freestar/stack-routes\.json", b)
    assert "freestar-viewd.service" not in b.split("systemctl enable")[1].split("'")[0], "the view service must not be enabled at boot"
    # the config default and the installed path agree
    assert "/usr/share/freestar/stack-routes.json" in (REPO / "daemons/front/src/config.rs").read_text()


FAKE_IPTABLES = """#!/bin/sh
echo "$*" >> "$CALLS"
[ "$1" = -w ] && [ "$2" -gt 0 ] 2>/dev/null || { echo "fake iptables-legacy: no -w <seconds>" >&2; exit 2; }
shift 2
op=$3; shift 3; rule="$*"
case "$op" in
  -C) grep -qxF -- "$rule" "$RULES" ;;
  -A) [ -n "${FAIL_ADD:-}" ] && exit 1; echo "$rule" >> "$RULES" ;;
  -D) grep -qxF -- "$rule" "$RULES" || exit 1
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


def test_add_puts_the_rule_in_once_and_del_removes_every_copy(tmp_path):
    for _ in range(3):
        p, rules = redirect(tmp_path, "add")
        assert p.returncode == 0, p.stderr
    assert rules == [RULE]
    (tmp_path / "rules").write_text(f"{RULE}\nPREROUTING -p udp --dport 4720 -j ACCEPT\n{RULE}\n")
    p, rules = redirect(tmp_path, "del")
    assert p.returncode == 0 and rules == ["PREROUTING -p udp --dport 4720 -j ACCEPT"] and p.stderr == ""
    p, _ = redirect(tmp_path, "del")
    assert p.returncode == 0 and p.stderr == ""


def test_a_failed_add_or_a_bad_argument_never_fails_the_service(tmp_path):
    p, rules = redirect(tmp_path, "add", FAIL_ADD="1")
    assert p.returncode == 0 and rules == [] and "stays direct" in p.stderr
    p, _ = redirect(tmp_path, "bogus")
    assert p.returncode == 0 and "usage" in p.stderr


def test_the_4700_and_4800_redirects_do_not_touch_each_others_rules(tmp_path):
    front = REPO / "os/overlay/usr/lib/freestar/front-redirect.sh"
    assert "4800" not in front.read_text() and "4700" not in REDIRECT.read_text()
