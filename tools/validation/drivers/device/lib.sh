# SPDX-License-Identifier: GPL-3.0-or-later
# Shared by swap.sh and imager.sh (sourced, not run): pause/resume
# zwoair_daemon.sh and stop the imager, as swap.sh always did.
# Written from docs/specs/drivers/pwrled_gpio.md, freestar commit 460123a.
# Defines functions only; sourcing it has no side effects.
# OBSERVED 2026-12-02: zwoair_daemon.sh restarts zwoair_imager every 2 s, so
# it is paused with SIGSTOP (pgrep still finds a stopped process).

# Sets $daemon to the zwoair_daemon.sh pid (empty if it is not running).
find_daemon() {
  daemon=$(pgrep -f zwoair_daemon.sh | head -1)
}

# Prints the pids (one per line) of live zwoair_imager processes. A zombie
# does not count: with the daemon (its parent) SIGSTOPped, the dead imager
# stays a zombie until resume (OBSERVED 2026-12-02), and pgrep alone still
# lists it. The state is the first field after the last ')' of
# $PROC/PID/stat ($PROC is /proc; the host tests point it elsewhere).
imager_pids() {
  for p in $(pgrep -x zwoair_imager); do
    st=$(sed 's/.*) //' "${PROC:-/proc}/$p/stat" 2>/dev/null | cut -d' ' -f1)
    [ -n "$st" ] && [ "$st" != Z ] && echo "$p"
  done
}

# True if a zwoair_imager process is alive (not a zombie).
imager_running() {
  [ -n "$(imager_pids)" ]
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
  ipids=$(imager_pids | tr "\n" " " | sed "s/ $//")
  echo "daemon resumed; imager pid=${ipids:-none}"
}

# Prints "PID COMM" for every process holding device node $1 open.
holders() {
  for p in /proc/[0-9]*; do
    ls -l "$p/fd" 2>/dev/null | grep -q " $1\$" && echo "${p#/proc/} $(cat "$p/comm")"
  done
}

# --- Holder procedure (swap.sh --stop-holders) -------------------------------
# Written from docs/specs/drivers/eaf.md, freestar commit c6a2e77.
# OBSERVED 2026-12-02 (controller, read-only): besides the imager,
# /dev/eaf-misc is held by the file server: `sudo .../zwoair_file_server`
# (root, ppid 1; it inherited the imager's descriptors and survives an imager
# restart) and its child. /dev/pwm-gpio-misc is also held by air_ble (user pi,
# ppid 1, cwd /tmp/bsa_server/config, started by bluetooth.sh as
# `/home/pi/ASIAIR/bin/air_ble &`). bsa_server must keep running.
# INFERRED from the imager's strings: a fresh imager relaunches the file
# server with `sudo <dir>zwoair_file_server > /dev/null 2>&1 &` when none runs
# (when exactly is unknown), so restart_holders waits for that first.
FS_BIN=/home/pi/ASIAIR/bin/zwoair_file_server
BLE_BIN=/home/pi/ASIAIR/bin/air_ble
fs_cwd=/
ble_cwd=/tmp/bsa_server/config
ble_user=pi
stopped_fs='' stopped_ble=''

# Pids of the file server: the sudo wrapper and its child (one per line).
# Anchored, so the imager's transient `sh -c "…; sudo …zwoair_file_server …"`
# launch shell does not count.
fs_pids() { pgrep -f "^(sudo )?$FS_BIN( |\$)"; }
ble_pids() { pgrep -x air_ble; }

# True if the tools that detach the restarted holders exist.
holder_tools_ok() {
  for t in setsid su sudo readlink; do
    command -v "$t" >/dev/null || { echo "missing $t"; return 1; }
  done
}

# Prints "pid=P user=U cwd=C cmd=..." for pid $1.
proc_desc() {
  echo "pid=$1 user=$(ps -o user= -p "$1" | tr -d ' ') cwd=$(readlink "/proc/$1/cwd")" \
    "cmd=$(tr '\0' ' ' <"/proc/$1/cmdline")"
}

# TERM the pids in $1 (space separated), KILL survivors after 5 s.
kill_wait() {
  [ -n "$1" ] || return 0
  # shellcheck disable=SC2086
  kill -TERM $1 2>/dev/null
  for _ in $(seq 10); do
    alive=
    for p in $1; do [ -d "/proc/$p" ] && alive="$alive $p"; done
    [ -z "$alive" ] && return 0
    sleep 0.5
  done
  # shellcheck disable=SC2086
  kill -KILL $alive 2>/dev/null; sleep 1
}

# Stops the holders of module $1's node other than the imager (stop it first):
# the file server for eaf and pwm_gpio, also air_ble for pwm_gpio. Records the
# cwd and user of what it stops, for restart_holders.
stop_holders() {
  case $1 in eaf|pwm_gpio) ;; *) return 0 ;; esac
  pids=$(fs_pids | tr '\n' ' ')
  for p in $pids; do
    echo "stopping file server: $(proc_desc "$p")"
    c=$(readlink "/proc/$p/cwd") && [ -n "$c" ] && fs_cwd=$c
    stopped_fs=1
  done
  kill_wait "$pids"
  [ "$1" = pwm_gpio ] || return 0
  pids=$(ble_pids | tr '\n' ' ')
  for p in $pids; do
    echo "stopping air_ble: $(proc_desc "$p")"
    c=$(readlink "/proc/$p/cwd") && [ -n "$c" ] && ble_cwd=$c
    u=$(ps -o user= -p "$p" | tr -d ' ') && [ -n "$u" ] && ble_user=$u
    stopped_ble=1
  done
  kill_wait "$pids"
}

# Brings back what stop_holders stopped (only that). The file server: wait up
# to 30 s for the imager to relaunch it, otherwise start it as the imager does,
# detached. air_ble: start it as $ble_user from $ble_cwd, detached. Each is
# re-checked 3 s later (a bad start dies within a second). Returns 1 if one
# is not running afterwards.
restart_holders() {
  hrc=0
  if [ -n "$stopped_fs" ]; then
    for _ in $(seq 30); do [ -n "$(fs_pids)" ] && break; sleep 1; done
    if [ -n "$(fs_pids)" ]; then
      echo "file server relaunched by the imager"
    else
      echo "file server not back after 30 s; starting it (cwd $fs_cwd)"
      (cd "$fs_cwd" && setsid sudo "$FS_BIN" </dev/null >/dev/null 2>&1 &)
    fi
    sleep 3
    [ -n "$(fs_pids)" ] || { echo "ERROR: file server is not running"; hrc=1; }
  fi
  if [ -n "$stopped_ble" ]; then
    if [ -z "$(ble_pids)" ]; then
      echo "starting air_ble as $ble_user (cwd $ble_cwd)"
      su -s /bin/sh "$ble_user" -c "cd '$ble_cwd' && setsid $BLE_BIN </dev/null >/dev/null 2>&1 &" \
        </dev/null >/dev/null 2>&1
    fi
    sleep 3
    [ -n "$(ble_pids)" ] || { echo "ERROR: air_ble is not running"; hrc=1; }
  fi
  return $hrc
}

# Prints the state of the imager, each holder and node $2's holders.
holder_states() {
  if imager_running; then echo "state: imager running pid=$(imager_pids | tr '\n' ' ')"
  else echo "state: imager NOT running"; fi
  for p in $(fs_pids); do echo "state: file server $(proc_desc "$p")"; done
  [ -n "$(fs_pids)" ] || echo "state: file server NOT running"
  if [ "$1" = pwm_gpio ]; then
    for p in $(ble_pids); do echo "state: air_ble $(proc_desc "$p")"; done
    [ -n "$(ble_pids)" ] || echo "state: air_ble NOT running"
  fi
  echo "state: $2 held by:"
  holders "$2" | sed 's/^/  /'
}
