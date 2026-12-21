# Stage 1 classification: the imager's system methods

The contract for stage 1 (`docs/superpowers/specs/2026-12-10-system-methods-design.md`). The machine-readable copy is
`daemons/system/classification.json` (`"version": 1`). The front routes by it, `freestar-system` dispatches and refuses by it,
and the parity harness probes from it. `tools/tests/test_system_classification.py` pins its rules.

## Question

The surface doc groups 72 methods as "network, power and system" (69) and "time and location" (3), by name only. For each one:
- Which of the five dispositions does it take?
- What does it read and write?
- What reply, codes and events does it produce?

## Source and method

READ: the Ghidra decompilation of `zwoair_imager` v3.5.0 (unit firmware 10.03, armhf), one handler per method. A handler is found
by its mangled name `_ZL<n><name>R4JSeq...`, and its address is the file prefix. String constants the decompiler left as `DAT_`
were resolved from the binary's load segments. Each handler was read for:
- names, members and types;
- error codes, and the side effects of the functions it calls.

No code was copied. Behaviour is described in my own words.

The spec catalog (`seestar-spec`, `catalog/control/methods/*.yaml`, firmware 9.31 basis) gave reply schemas and the codes a
handler forwards from a thread-local error value. Error texts come from the code table in `daemons/image-filer/spec/control/errors.md`.

How the codes in the JSON are built:
- **`answer` and `refuse` entries:** Freestar's exact codes.
- **Top-level `errors`:** `{"103": "method not found"}`, the stock reply for a name in no table. `freestar-system` uses it for a
  method missing from the classification, which the front should never send it.
- **`semantics`:** only on `answer` entries. It gives the exact values `freestar-system` must produce (next section).
- **`stock`, `write_through` and `front` entries:** stock's codes. These are the v3.5.0 handler's explicit codes, plus the catalog's
  codes for its thread-local paths, minus the dispatcher codes 100 and 200. They describe stock, for the harness and for later
  stages.
- **`root`:** marks the methods whose handler, or its shutdown worker, runs `sudo`. Callees of the other stock handlers were not
  audited for root.

Rule used for `answer` and `write_through`: Freestar answers a getter only if every stock writer of its value reaches Freestar,
and seeds a write-through value only from a stock getter that exposes it. When in doubt: `stock`, with the doubt as the reason.

## Result

| disposition | count |
|---|---:|
| `answer` | 5 |
| `write_through` | 1 |
| `refuse` | 8 |
| `front` | 2 |
| `stock` | 61 |
| total | 77 |

The 77 entries are:
- the 72 surface names;
- `pi_station_list` and `pi_station_remove`, network methods that the surface doc filed under other groups;
- the three guider methods `pi_set_time`, `get_user_location` and `set_user_location`.

Five design examples did not hold once their handlers were read. Each is now `stock`, and the table gives the reason:
- `pi_get_info`;
- `get_disk_volume`;
- `set_app_setting`;
- `set_merid_setting`;
- `cali_user_location`.

## Answer semantics

Every `answer` entry ignores `params`, emits no event and needs no root. Each entry's `semantics` object in the JSON carries the
same values.

- **`test_connection`.** The result is the fixed string `server connected!`. READ `test_connection` @0x000610cc.
- **`test`.** The result is always the integer 0. Stock loads a photometry file and discards it, and Freestar need not.
  READ `test` @0x00067d1c.
- **`need_reboot`.** The result is a boolean: true when the path `/tmp/zwo/mini_boot_updated` is accessible (exists), else false.
  READ `need_reboot` @0x00075158.
- **`pi_get_time`.** The result is an object. Its members come in this order, and the order matters:
  `year`, `mon`, `day`, `hour`, `min`, `sec`, `time_zone`.
  - The first six are integers from the system clock in local time.
  - `year` is the full year, such as 2026.
  - `mon` runs from 1 to 12.
  - `time_zone` is the contents of `/etc/timezone` with its trailing newline (and any carriage return) stripped, as stock does
    (confirmed on the unit 2026-12-10 by the parity harness). Leading and interior characters are kept.
  - When `/etc/timezone` cannot be read or is empty once stripped, the reply is error 207 `fail to operate`, with no result.

  READ `pi_get_time` @0x00078e3c. The names of the first four members were resolved from the binary's string table.
- **`get_power_supply`.** Always the error reply: code 210 `not supported`, with no result. READ `get_power_supply` @0x00050570.

## Owned `set_setting` members

`set_setting` is `write_through` with `seed_getter: "get_setting"`. Freestar takes a request only when every member is one of these:

| member | stock effect (READ) | why owned |
|---|---|---|
| `lang` | sets the voice-prompt language; an unknown name gives 210 | read only by sound and factory code; reported by `GetSetting` |
| `beep_volume` | sets the beeper volume in the GPIO controller; failure gives 207 | sound only; reported by `GetSetting` |

Not owned, so a request with any of these goes to stock whole:
- `auto_power_off`: it sets the idle power-off flag in the test-setting block (a non-bool gives 106). `CheckActive` @0x000c52c4,
  called from `RefreshPiTemp` @0x000d986c, reads that flag. When it is set and the unit is idle, the stock imager starts its own
  shutdown. The stock imager consumes it, so it is not owned (fix round 1 ruling).
- `temp_unit`: it changes the image file-name fields.
- `dark_mode`: the view start and stop paths read it to drive the power LED.
- `beep_sec`: no getter reports it, so there is nothing to seed from.
- `usb_en_eth`, `ap_changed`, `password`, `connect_lock`, `alpaca_enable`, `typec_mode`: network, security or service control,
  some of it through scripts.
- `guest_mode`, `master_cli`, `cli_name`, `cli_uuid`: never owned (Global Constraints).
- Every imaging, stacking, focus, location and wide-camera member.

Behaviour that bears on write-through:
- **Success reply.** Stock replies with result int 0.
- **The `Setting` event.** After a successful change, stock emits `Setting`, listing the changed members, on its event path.
  Stock processes the write first, so stock still emits it. `freestar-system` must not emit it again, or the client gets it twice.
- **A reset in progress.** Stock refuses `set_setting` with 524 while a reset transaction is pending.
- **Guest clients.** A non-master guest reaches the guest handler `set_setting_guest`. It accepts only identity members and gives
  109 for anything else, so a guest's write never reaches Freestar. The front's relayed connection is local (127.0.0.1), so in
  practice stock uses the main table for it.

## Power

`pi_reboot` and `pi_shutdown` stay `stock`, with `pre_action: null`. No single stock method reproduces what stock does first.

Each handler starts the shutdown worker and replies int 0. A worker that is already running gives 268, and a failed thread start
gives 212. The stock sequence is READ in `ShutdownFunc`, `ShutdownAction` and `auto_shutdown.sh`. The order inside each function
is READ; the order between the worker and the exit path is INFERRED.
1. The worker records shutdown or reboot, stops the event server and disconnects from the cloud.
2. Write `/tmp/zwo/shutting_down`, holding the reboot flag.
3. Play the power-down prompt (sound 13 for shutdown, 46 for reboot).
4. Stop any auto goto and close the camera.
5. Cut the camera sensor power through sudo.
6. Back up the logs.
7. Move the focuser to its stored focal position.
8. Run the GPIO controller's before-shutdown step.
9. Run `auto_shutdown.sh`, which:
   - kills alpaca, the guider and the imager in turn;
   - homes the mount with the vendor tool `AM_Test -h`;
   - syncs;
   - then runs `reboot -f`, or for a shutdown `shutdown -h now`, or `reboot charge` when the charger reports Charging.

A `systemctl reboot` would skip all of this, including folding the arm home.

## Guider methods

`pi_set_time`, `get_user_location` and `set_user_location` have no imager handler. Their catalog cards are guider cards. The stock
imager relays any unknown method to the guider on 4400. So they are `stock` with the reason "guider method".

## Classification
| method | group | disposition | reason | evidence |
|---|---|---|---|---|
| `cali_user_location` | location | `stock` | reports calibration and 3PPA location offsets the imager holds for goto and alignment | READ `cali_user_location` @0x000739f4; `PrintClibLoc` |
| `charge_only` | system | `stock` | simulates removal of the type-C storage in the imager's hot-plug state | READ `charge_only` @0x0006147c |
| `check_internet` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `check_internet` @0x0005f56c |
| `clear_app_state` | system | `stock` | hides an entry in the imager's function-state tree | READ `clear_app_state` @0x0006169c |
| `clear_autosave_err` | system | `stock` | clears the imager's capture or plan-target error | READ `clear_autosave_err` @0x0006b9d0 |
| `clear_downgrade` | system | `stock` | appends the updater's downgrade marker through a sudo shell command; belongs with the updater | READ `clear_downgrade` @0x00062290 |
| `eject_disk` | system | `stock` | unmounts storage through the imager's hot-plug state; the save path may change | READ `eject_disk` @0x00063854 |
| `factory_test_control` | factory | `refuse` | refused: never rebuilt (design anti-goal): factory operations: delete user data and licence files, shipping mode | READ `factory_test_control` @0x00083ae8 |
| `format_emmc` | factory | `refuse` | refused: never rebuilt (design anti-goal): destroys the internal storage | READ `format_emmc` @0x00074590 |
| `get_app_setting` | settings | `stock` | free-form keys; stock code also writes and removes keys in that group (GPIO output migration, autogoto default), so a copy can drift | READ `get_app_setting` @0x00080770; `AutoGotoFunc`, `LoadSetting`, `GPIOController::Init` |
| `get_app_state` | info | `stock` | reports the imager's function states (view, stack, goto, plans) | READ `get_app_state` @0x0007aa28 |
| `get_device_state` | info | `stock` | merges camera, mount, focuser, storage and settings state the stock imager owns | READ `get_device_state` @0x00098c44 |
| `get_disk_volume` | info | `stock` | chooses the volume from the imager's storage hot-plug state (current slot, USB disk), which Freestar does not track | READ `get_disk_volume` @0x0008493c; `CStorageHotPlug::GetMountPath`, `CStorageHotPlug::isStorageMounted`, `get_app_storage_id` @0x002ba8a4, `GetDiskInfo` @0x006f6e20 |
| `get_factory_test_state` | factory | `refuse` | refused: never rebuilt (design anti-goal): factory test state; its altitude query can start mount and LED work | READ `get_factory_test_state` @0x0005dba0 |
| `get_merid_setting` | settings | `stock` | its value is also changed by set_merid_setting requests that carry members no getter exposes, which must stay stock | READ `get_merid_setting` @0x0005c204; `GetMeridSetting` |
| `get_pcdid` | info | `stock` | no known sender; on a failed ADC read the stock handler sends no reply at all, which parity cannot match | READ `get_pcbid` @0x0007563c (the handler symbol is `get_pcbid`; the wire name is `get_pcdid`) |
| `get_power_supply` | info | `answer` | always the 210 error, no result | READ `get_power_supply` @0x00050570 |
| `get_setting` | settings | `stock` | reports imaging, stacking, camera and network state Freestar does not hold | READ `get_setting` @0x00098318; `GetSetting` @0x0008dee4 |
| `get_test_setting` | settings | `stock` | heater, cooler, 5 GHz and goto-simulation flags read by imaging and network code | READ `get_test_setting` @0x00076040 |
| `get_user_location` | location | `stock` | guider method: the stock imager relays it to the guider on 4400 | READ: no imager handler; guider catalog method (`daemons/guider/spec/catalog/guider/methods/`) |
| `get_verify_str` | system | `front` | handshake, answered by the front | READ: not in the imager tables (port-level check); `daemons/front/src/session.rs` |
| `is_downgraded` | info | `stock` | pair of clear_downgrade (root shell write); the updater's marker-file rule is not yet specified | READ `is_downgraded` @0x0007523c |
| `is_func_work` | system | `stock` | reads the imager's running function states | READ `is_func_work` @0x00074ec4 |
| `list_mass_storage` | info | `stock` | lsusb parsing rules (speed classes, hub subtraction) not yet specified; no known sender | READ `list_mass_storage` @0x0009c730 |
| `need_reboot` | info | `answer` | true when `/tmp/zwo/mini_boot_updated` exists | READ `need_reboot` @0x00075158 |
| `pi_encrypt` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_encrypt` @0x00065f2c |
| `pi_get_ap` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_get_AP` @0x0005d6e4 |
| `pi_get_ap_channel` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_get_ap_channel` @0x00078be8 |
| `pi_get_info` | info | `stock` | values come from the imager's power-status cache (charger, battery, temperature bands, type-C); string vocabulary and bands not yet specified | READ `pi_get_info` @0x0005dc40; `CPiStatusChecker::FormatStatus`, `CPiStatusChecker::BatteryChange` |
| `pi_get_time` | time | `answer` | system clock fields plus the contents of `/etc/timezone`; 207 when that file cannot be read | READ `pi_get_time` @0x00078e3c |
| `pi_is_verified` | system | `stock` | ZWO hardware licence check; not part of the front's handshake and not rebuilt | READ `pi_is_verified` @0x0007551c; `hardwareVerify` |
| `pi_output_get` | system | `stock` | reads the imager's GPIO controller cache (heater and aux outputs used by imaging) | READ `pi_output_get` @0x00077238 |
| `pi_output_get2` | system | `stock` | reads the imager's GPIO controller cache (heater and aux outputs used by imaging) | READ `pi_output_get2` @0x0007699c |
| `pi_output_set` | system | `stock` | drives GPIO and PWM outputs (heater, DSLR, beeper) the imaging code also drives | READ `pi_output_set` @0x0009cd90 |
| `pi_output_set2` | system | `stock` | drives GPIO and PWM outputs (heater, DSLR, beeper) the imaging code also drives | READ `pi_output_set2` @0x0009bf58 |
| `pi_reboot` | power | `stock` | stock shutdown runs a sequence Freestar does not reproduce yet: marker file, power-down sound, stop goto, close camera, camera power off, log backup, focuser to focal position, GPIO before-shutdown, kill imager/guider/alpaca, mount home by vendor tool, then reboot -f | READ `pi_reboot` @0x00065dc4; `StartShutdown`, `ShutdownFunc`, `ShutdownAction`; `auto_shutdown.sh` |
| `pi_set_5g` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_set_5g` @0x00065bcc |
| `pi_set_ap` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_set_AP` @0x000986e0 |
| `pi_set_time` | time | `stock` | guider method: the stock imager relays it to the guider on 4400 | READ: no imager handler; guider catalog method (`daemons/guider/spec/catalog/guider/methods/`) |
| `pi_shutdown` | power | `stock` | stock shutdown runs a sequence Freestar does not reproduce yet: marker file, power-down sound, stop goto, close camera, camera power off, log backup, focuser to focal position, GPIO before-shutdown, kill imager/guider/alpaca, mount home by vendor tool, then shutdown -h now, or reboot charge while charging | READ `pi_shutdown` @0x00065e78; `StartShutdown`, `ShutdownFunc`, `ShutdownAction`; `auto_shutdown.sh` |
| `pi_station_auto_connect` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_auto_connect` @0x0006581c |
| `pi_station_close` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_close` @0x000656b4 |
| `pi_station_list` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_list` @0x00073164 |
| `pi_station_open` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_open` @0x00065768 |
| `pi_station_remove` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_remove` @0x000658cc |
| `pi_station_scan` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_scan` @0x000844ac |
| `pi_station_select` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_select` @0x000659cc |
| `pi_station_set` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_set` @0x0006d3e0 |
| `pi_station_state` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `pi_station_state` @0x0005d534 |
| `pi_vl805_version` | info | `stock` | Pi 4 USB-controller tool run with sudo; the S50 has no such controller; no known sender | READ `pi_vl805_version` @0x00074b08 |
| `play_sound` | system | `stock` | the speaker and voice prompts are driven by the imager's sound player; the stock guider also sends it locally | READ `play_sound` @0x0006973c |
| `popen` | factory | `refuse` | refused: never rebuilt (design anti-goal): runs an arbitrary shell command | READ `popen` @0x00074c2c |
| `remote_disconnect` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `remote_disconnect` @0x00063cf4 |
| `remote_disjoin` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `remote_disjoin` @0x00063d88 |
| `remote_join` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `remote_join` @0x0006d04c |
| `reset_factory_focal_pos` | factory | `refuse` | refused: never rebuilt (design anti-goal): overwrites the stored focus position with the factory value | READ `reset_factory_focal_pos` @0x000832c0 |
| `reset_setting` | settings | `stock` | params are an item list, and every resettable key is imaging or stacking state | READ `reset_setting` @0x0009103c; `getResetSettingDescriptors` |
| `reset_setting_commit` | settings | `stock` | second-camera reset transaction; every resettable key is imaging or stacking state | READ `reset_setting_commit` @0x0008c44c |
| `reset_setting_prepare` | settings | `stock` | second-camera reset transaction; every resettable key is imaging or stacking state | READ `reset_setting_prepare` @0x0008b1b8 |
| `reset_setting_rollback` | settings | `stock` | second-camera reset transaction; every resettable key is imaging or stacking state | READ `reset_setting_rollback` @0x0006b7b8 |
| `set_app_setting` | settings | `stock` | free-form keys, so no member list can be owned; autogoto reads autogoto_exp_us from the same group | READ `set_app_setting` @0x00063e38; `AutoGotoFunc`, `LoadSetting`, `GPIOController::Init` |
| `set_local_storage_info` | system | `stock` | sets the imager's storage slot; refused by the S50's process type | READ `set_local_storage_info` @0x00067f64 |
| `set_merid_setting` | settings | `stock` | merid_over_min and merid_before_min have no stock getter to seed from; meridian flip and autogoto read them | READ `set_merid_setting` @0x00063638; `SetMeridSetting`, `GetMeridSetting`; readers `MeridianFlip`, `AutoGotoFunc`, `AutoSavePlan` |
| `set_power_led_mode` | system | `stock` | not in the v3.5.0 tables: stock relays it to the guider or answers 103 | READ: absent from the v3.5.0 tables (`imager-request-surface.md`, Handler mapping) |
| `set_setting` | settings | `write_through` | stock first; Freestar takes it only when every member is owned (list below) | READ `set_setting` @0x0009248c; `GetSetting` @0x0008dee4; `set_setting_guest` @0x00061128, `SetSettingGuest` |
| `set_test_setting` | settings | `stock` | writes heater, cooler, 5 GHz and goto-simulation flags read by imaging and network code | READ `set_test_setting` @0x00062470 |
| `set_user_location` | location | `stock` | guider method: the stock imager relays it to the guider on 4400 | READ: no imager handler; guider catalog method (`daemons/guider/spec/catalog/guider/methods/`) |
| `set_wifi_country` | network | `stock` | network group stays with stock until the Wi-Fi stage | READ `set_wifi_country` @0x00065acc |
| `start_demonstrate` | factory | `refuse` | refused: never rebuilt (design anti-goal): demo mode slews the mount to random positions | READ `start_demonstrate` @0x00061c24 |
| `start_func` | system | `stock` | starts the GoPixel centering function, which moves the mount | READ `start_func` @0x00068218 |
| `stop_demonstrate` | factory | `refuse` | refused: never rebuilt (design anti-goal): pair of start_demonstrate, which is refused | READ `stop_demonstrate` @0x00061bc0 |
| `stop_func` | system | `stock` | stops an imager function thread | READ `stop_func` @0x00061538 |
| `test` | info | `answer` | fixed integer 0; the stock handler only loads a file and discards it | READ `test` @0x00067d1c |
| `test_connection` | info | `answer` | fixed literal reply | READ `test_connection` @0x000610cc |
| `trigger_test_crash` | factory | `refuse` | refused: never rebuilt (design anti-goal): deliberately crashes the imager | READ `trigger_test_crash` @0x000507e0 |
| `update_comet_txt` | system | `stock` | installs comet data used by planning and annotation, through a shell move | READ `update_comet_txt` @0x0006b5d8 |
| `verify_client` | system | `front` | handshake, answered by the front | READ: not in the imager tables (port-level check); `daemons/front/src/session.rs` |

## Evidence

- **READ:** the handlers named in the table (v3.5.0, `iscope_decompiled/zwoair_imager`), and `auto_shutdown.sh` from the same
  package.
- **The catalog** at `seestar-spec` gave reply schemas and the codes of thread-local paths. Those codes are on a 9.31 basis.
- **OBSERVED:** none. This pass was desk-only, and no unit was touched.

## Still unknown

- **`pi_get_info`.** To answer it, Freestar needs the exact `charger_status` and `battery_temp_type` vocabulary and the
  over-temperature thresholds of `CPiStatusChecker`.
- **`get_disk_volume`.** Is the storage selection with no params always the internal store on an S50 with no USB disk? If so,
  `get_disk_volume` could become `answer`.
- **Power.** Can a Freestar power path reproduce the stock shutdown sequence (above), the mount homing and the charge-mode reboot
  among them?
- **The guider methods.** Does `freestar-guider` answer them? `daemons/guider/src/methods.rs` has no handler for those names, so on
  a boot where it serves 4400 they may get 103.
