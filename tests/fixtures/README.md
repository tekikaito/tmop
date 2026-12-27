# Reader fixtures

Raw input of TMOP's readers, for the tests of their pure decoders (#244). See TESTING.md,
"Reader fixtures", for which reader reads which file and which readers have none.

## windows/

What Windows filled in for TMOP's Windows readers, captured on one machine and read by the
decoders in `src/metrics/windecode.rs`, `src/process/windecode.rs`, `src/pro/drivers/windecode.rs`
and `src/pro/power/windecode.rs`.

- **Machine:** Windows 11 (2026), 16 logical processors, one discrete and one integrated GPU plus
  a virtual adapter, one NVMe disk, wired Ethernet, no battery and no ACPI thermal zones. Not
  elevated.
- **Second part of #244:** `system_times.bin`, `system_performance_information.bin`,
  `volume_space.bin`, `registry_*.bin`, `process_command_line.bin`, `process_architecture.bin`,
  `process_times.bin`, `services_drivers.bin`, `service_config_disk.bin`,
  `system_power_status.bin` and `system_battery_state.bin` were captured on the same machine;
  their base address is 0, or `NEUTRAL_BASE` where the buffer holds pointers.
- **Format:** each `.bin` file is the magic `TMOPFIX1`, the address the system filled the buffer
  at (u64, little-endian; the pointers inside PDH arrays, the process list, the command line and
  the service list are absolute), a count (u32: PDH's item count, the service list's entries, the
  registry records, the bytes `SystemPerformanceInformation` filled; else 0), 4 reserved bytes,
  then the buffer as the call returned it.
- **Capture again:** on Windows, not elevated, from the repository root:

  ```sh
  TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact metrics::imp::tests::capture_fixtures
  TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact process::win::tests::capture_process_fixture
  TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact metrics::imp::tests::capture_system_fixtures
  TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact process::win::tests::capture_process_details_fixtures
  TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact pro::drivers::tests::capture_driver_fixtures
  TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact pro::power::win::tests::capture_power_fixtures
  ```

  The values change with every capture: update the expected values in the fixture tests in the
  same commit, and read every file (its text: `perl -ne 'print "$1\n" while /((?:[ -~]\0){4,})/g'`)
  before committing it.

### What was changed in the captured bytes

Nothing in a fixture may describe the capturing machine beyond what the tests need: no user or
machine name, serial number, hardware address, path, program name, model name, boot or capture
time, or time zone. The capture tests scrub the bytes with the functions in
`windecode::fixture` (`scrub_*`), so a new capture comes out as neutral as these files, and
`fixtures_hold_no_machine_data` checks the result. Time stamps are shifted so the earliest is
2020-01-01T00:00:00Z (`NEUTRAL_FILETIME`); the differences between them stay. Everything else is
as Windows returned it.

| File | Changed |
|---|---|
| `system_process_information.bin` | Only the first 40 of the machine's records, the 40th made the end of the chain. The image name of each program that is not part of Windows replaced by `appNN.exe` (its length field shortened to match, its maximum length set to the length + 2 in every record); every process's and thread's create time shifted to the neutral date; every thread's start address zeroed. No user names, paths or command lines are in this structure. |
| `pdh_gpu_engine.bin` | 43 of 614 instances (per adapter and engine type the two busiest processes and every one at work); the items and names as captured, the names packed after the items and their pointers rewritten for the same base address. |
| `storage_device_descriptor.bin` | The product id replaced by `NVMe SSD Model 0000` and the firmware revision by `FW000000` (a vendor id would become `Vendor0...`; each the length of the captured one), the serial number replaced by zeros, the raw device properties zeroed. |
| `processor_power.bin` | The clocks scaled so the highest is 4000 MHz (the captured one names the processor model). |
| `adapter_perfdata_*.bin` | The memory clocks and bandwidths (bytes 8-48) zeroed (they name the GPU model); the temperature kept. |
| `disk_performance.bin` | `QueryTime` (the system time) set to the neutral date. |
| `pdh_energy_meter_raw.bin` | The time stamps (local time) shifted to the neutral date. |
| `process_command_line.bin` | This test's own command line: its text replaced by `"C:\Program Files\App\app.exe" --option value` (`NEUTRAL_COMMAND_LINE`), the pointer rewritten for the neutral address `0x100000000` (`NEUTRAL_BASE`, in place of a heap address), the rest of the 32 KiB buffer left out. |
| `process_times.bin` | `GetProcessTimes` of this test's process: the creation time set to the neutral date, the exit time to 0. |
| `volume_space.bin` | `GetDiskFreeSpaceExW` of C: (free to the caller, size): the size set to 1 TiB (`NEUTRAL_VOLUME`), the free space to the same share of it in whole GiB. |
| `registry_cpu_mhz.bin`, `registry_display_class.bin` | Only the values the readers ask for (`~MHz`; `DriverDesc`, `HardwareInformation.qwMemorySize`, `HardwareInformation.MemorySize` of each display class subkey), in a small record format (`windecode::fixture::encode_registry`); a subkey that only repeats a Windows driver already kept is left out (one remote display adapter stays). The base clock set to 3000 MHz; driver names that are not part of Windows replaced by `Display adapter N`; a 64-bit memory size above 4 GiB set to 8 GiB (`NEUTRAL_VRAM`). |
| `services_drivers.bin` | Of the kernel and file system drivers, only those in `WINDOWS_DRIVERS` (part of Windows) and three others renamed `driver01`-`driver03`, put after them (their place in the sorted list would hint at their names); every display name replaced by the name (a captured one could be translated or name a vendor); the strings packed after the entries and the pointers rewritten for `NEUTRAL_BASE`. |
| `service_config_disk.bin` | The `disk` driver's configuration: its fixed part and image path as captured, its other strings left out (pointers null), the path packed after it for `NEUTRAL_BASE`. |
| `if_table.bin` | 5 of the machine's rows (the counted adapter and four others), the count set to 5. In each row the interface and network GUIDs zeroed, the alias and description replaced by `Interface N` and `Network adapter N`, the hardware addresses by `02:00:..:0N`. |

The other files (PDH arrays of disks, processors and GPU memory;
`SystemProcessorPerformanceInformation`; `MEMORYSTATUSEX`; `PERFORMANCE_INFORMATION`;
`VOLUME_DISK_EXTENTS`; `GetSystemTimes` in `system_times.bin`; `SystemPerformanceInformation` in
`system_performance_information.bin`; `IsWow64Process2` (process and native machine) in
`process_architecture.bin`; `SYSTEM_POWER_STATUS` and `SYSTEM_BATTERY_STATE` of this machine
without a battery) hold counters, durations, sizes and flags only and are unchanged. The files
that are not a whole structure as the system wrote it (`system_times.bin`, `volume_space.bin`,
`process_architecture.bin`, `process_times.bin`) hold the call's outputs in order as
little-endian integers.

### Hand-written inputs

Hardware this machine lacks is covered by inputs written in the tests from Microsoft's
documentation and marked "hand-written" there: an Intel GPU's engine names, more than 64
logical processors (processor groups), ACPI thermal zones, a SATA disk's descriptor, a driver
without a GPU temperature, a suspended process, 32-bit and ARM processes, older display drivers'
registry values, a laptop battery and the battery driver's unknown values. HWiNFO, PawnIO and
NVML are not used on this machine, so their input is hand-written only: HWiNFO's shared memory in
the layout its SDK documents (`hwinfo::tests::documented_image`), PawnIO's register values from
AMD's and Intel's descriptions, NVML's answers from its documentation; none of these tests calls
a driver or library.

## linux/

Input of the Linux decoders (`src/metrics/procfs.rs`, `src/metrics/drm_fdinfo.rs`). None of it
was captured from a machine: the repository does not record a source machine for any of it, so
it is all treated as hand-written. The files keep LF line ends (`.gitattributes`); the tests make
the BOM and CRLF variants themselves (rule 56, TESTING.md).

| File | Origin |
|---|---|
| `proc_stat.txt` | `/proc/stat`, hand-written in the kernel's layout: three online CPUs (CPU 2 offline). |
| `proc_meminfo.txt` | `/proc/meminfo`, hand-written in the kernel's layout. |
| `proc_diskstats.txt` | `/proc/diskstats`, hand-written in the kernel's layout: RAM, loop, SATA, NVMe, LVM and optical devices and partitions. |
| `drm_fdinfo_i915_doc.txt` | The i915 example of the kernel's `Documentation/gpu/i915.rst`, as printed there. |
| `drm_fdinfo_xe_doc.txt` | The xe example of the kernel's `Documentation/gpu/xe/xe-drm-usage-stats.rst`, as printed there. |
| `drm_fdinfo_amdgpu.txt` | An amdgpu client as the kernel's format strings (`drm_file.c`, `amdgpu_fdinfo.c`) print it, with made-up values (the kernel documents no amdgpu example). |

Short inputs stay in the tests, all hand-written: `metrics::procfs::tests` (cpuinfo of x86 with
a made-up model name and of Arm boards, temperatures, uptime, file-nr, loadavg, mountinfo),
`process::procfs::tests` (`/proc/<pid>/stat`, `status`, `io`, `cmdline`, ELF headers, `.desktop`
entries), `pro::sysfmt::tests` (os-release, a `.desktop` entry), `pro::power::parse::tests`
(sysfs power supplies, cpufreq, `powerprofilesctl list`).

## assistant/eval/

The 30 cases of the measurement program for the assistant (`examples/assistant_eval`, see "Measuring a
model for the assistant" in TESTING.md): 15 clean-ups and 15 diagnoses. All hand-written and made up:
no app, device, drive, service or file name in them is from a PC. A file holds what the system would have
said and, under `expect`, what a good answer names. Ids are given by TMOP: `c1` is the largest candidate,
`f1` the worst finding.

## macos/

Input of the macOS decoders. None captured; all hand-written.

| File | Origin |
|---|---|
| `launchd_agent.plist` | A launchd agent's XML property list, hand-written, with a comment, entities, nested dicts and data, read by `src/pro/plist.rs`. |

Short inputs stay in the tests, all hand-written: `metrics::mac_parse::tests` (mach CPU ticks,
`vm_statistics64` counts, route messages, IOKit disk and GPU statistics, sysctl values),
`pro::plist::tests` (binary plists built byte by byte), `pro::sysfmt::tests` (an XML plist),
`pro::power::parse::tests` (`pmset -g batt`, `pmset -g custom`, `pmset -g`, `ioreg` battery
plists).
