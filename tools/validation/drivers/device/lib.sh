# SPDX-License-Identifier: GPL-2.0
# Shared by swap.sh and imager.sh (sourced, not run): pause/resume
# zwoair_daemon.sh and stop the imager, as swap.sh always did.
# Written from docs/specs/drivers/pwrled_gpio.md, seestar-os commit 460123a.
# Defines functions only; sourcing it has no side effects.
# OBSERVED 2026-12-02: zwoair_daemon.sh restarts zwoair_imager every 2 s, so
# it is paused with SIGSTOP (pgrep still finds a stopped process).

# Sets $daemon to the zwoair_daemon.sh pid (empty if it is not running).
find_daemon() {
  daemon=$(pgrep -f zwoair_daemon.sh | head -1)
}

# True if a zwoair_imager process is alive. A zombie does not count: with the
# daemon (its parent) SIGSTOPped, the dead imager stays a zombie until resume
# (OBSERVED 2026-12-02), and pgrep alone still lists it. The state is the
# first field after the last ')' of /proc/PID/stat.
imager_running() {
  for p in $(pgrep -x zwoair_imager); do
    st=$(sed 's/.*) //' "/proc/$p/stat" 2>/dev/null | cut -d' ' -f1)
    [ -n "$st" ] && [ "$st" != Z ] && return 0
  done
  return 1
}

# Pauses the daemon, then stops zwoair_imager (TERM, then KILL after 10 s).
stop_imager() {
  [ -n "$daemon" ] && kill -STOP "$daemon"
  pkill -TERM -x zwoair_imager
  for i in $(seq 20); do imager_running || break; sleep 0.5; done
  imager_running && { pkill -KILL -x zwoair_imager; sleep 1; }
  echo "imager stopped (daemon $daemon paused)"
}

# Resumes the daemon and waits up to 30 s for it to relaunch the imager. A
# not-yet-reaped zombie of the old imager must not end the wait early.
resume() {
  [ -n "$daemon" ] && kill -CONT "$daemon"
  for i in $(seq 30); do sleep 1; imager_running && break; done
  echo "daemon resumed; imager pid=$(pgrep -x zwoair_imager)"
}

# Prints "PID COMM" for every process holding device node $1 open.
holders() {
  for p in /proc/[0-9]*; do
    ls -l "$p/fd" 2>/dev/null | grep -q " $1\$" && echo "${p#/proc/} $(cat "$p/comm")"
  done
}
