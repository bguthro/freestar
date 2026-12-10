"""Group the seestar-spec control catalog by imager subsystem. Usage: imager_surface.py <catalog/control> <command-usage.md>.
Prints markdown (counts, then the method table). Keyword rules are a first cut: a method matches the first rule that fits."""
import re, sys
from pathlib import Path

RULES = [  # (subsystem, needs, regex)
    ("polar alignment", "camera, mount, solver", r"pa_|polar|3ppa|align"),
    ("plate solving and annotation", "solver", r"solve|annotat|astro|plate|constell|photometry|star_(detect|match)"),
    ("focus and filter wheel", "camera, focuser", r"focus|focuser|wheel|filter|eaf"),
    ("mosaic, plans and object lists", "none", r"mosaic|plan|_list|^add_|^del_|obj|schedule|sequence|target"),
    ("time and location", "none", r"time|location|zone|date"),
    ("mount and motion", "mount", r"^scope_|goto|park|move|slew|track|horizon|sync|compass|mount|pierside"),
    ("stacking and viewing", "camera, storage", r"stack|view|iscope|liveview|sun|dither|lp_|wide|expo|frame"),
    ("camera and recording", "camera, storage", r"camera|gain|bin|dark|flat|bias|sensor|temp|heater|dew|img|image|photo|video|record|snap|stream|avi|cap"),
    ("network, power and system", "none", r"wifi|network|ssid|ap_|power|shutdown|reboot|battery|storage|disk|firmware|ver|update|log|setting|state|device|pi_|verify|sn$|hostname|eth|volume|beep|led|lock|client|sd_|usb|reset|test|pcdid"),
    # second pass: names the first-cut rules missed (assigned by reading each name)
    ("camera and recording", "camera, storage", r"^(get_controls|get_control_value|set_control_value|set_isp_fps|get_calib_param|set_calib_param|fits_to_jpg|set_motion_detection|start_motion_monitor|stop_motion_monitor|start_create_hpc)$"),
    ("plate solving and annotation", "solver", r"^(get_find_star_result|start_find_star|stop_find_star|get_focal_length|set_focal_length|get_fov|get_comet_position|check_ai_process|start_ai_process|upload_refstar_info)$"),
    ("mount and motion", "mount", r"^(get_merid_delta|get_go_cmd|start_smart_follow|stop_smart_follow)$"),
    ("album and files", "storage", r"^(get_albums|file_rename|set_is_favorite|set_page|stop_send)$"),
    ("network, power and system", "none", r"^(charge_only|check_internet|clear_autosave_err|clear_downgrade|format_emmc|is_downgraded|play_sound|popen|remote_disconnect|remote_disjoin|remote_join|is_func_work|start_func|stop_func|start_demonstrate|stop_demonstrate)$"),
]

def main(cat, usage):
    names = sorted(p.stem for p in Path(cat, "methods").glob("*.yaml"))
    text = Path(usage).read_text()
    sec = text.split("## control", 1)[1].split("\n## ", 1)[0]
    unused = set(re.findall(r"`([a-z0-9_]+)`", sec.split("Unused (no sender found):", 1)[-1]))
    rows, counts = [], {}
    for n in names:
        sub, needs = next(((s, d) for s, d, rx in RULES if re.search(rx, n)), ("other", "unknown"))
        sender = "none found" if n in unused else "app or imager"
        rows.append((n, sub, needs, sender)); counts[sub] = counts.get(sub, 0) + 1
    print("| subsystem | methods |\n|---|---:|")
    for s, c in sorted(counts.items(), key=lambda x: -x[1]): print(f"| {s} | {c} |")
    print(f"\n| method | subsystem | needs | sender |\n|---|---|---|---|")
    for r in sorted(rows, key=lambda r: (r[1], r[0])): print("| " + " | ".join(r) + " |")

if __name__ == "__main__": main(*sys.argv[1:3])
