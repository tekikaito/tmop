# Reader fixtures

Raw input of TMOP's readers, for the tests of their pure decoders (#244). See TESTING.md,
"Reader fixtures", for which reader reads which file and which readers have none.

## windows/

What Windows filled in for TMOP's Windows readers, captured on one machine and read by the
decoders in `src/metrics/windecode.rs` and `src/process/windecode.rs`.

- **Machine:** Windows 11 (2026), 16 logical processors, one discrete and one integrated GPU plus
  a virtual adapter, one NVMe disk, wired Ethernet, no battery and no ACPI thermal zones. Not
  elevated.
- **Format:** each `.bin` file is the magic `TMOPFIX1`, the address the system filled the buffer
  at (u64, little-endian; the pointers inside PDH arrays and the process list are absolute), a
  count (u32: PDH's item count, else 0), 4 reserved bytes, then the buffer as the call returned it.
- **Capture again:** on Windows, not elevated, from the repository root:

  ```sh
  TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact metrics::imp::tests::capture_fixtures
  TMOP_CAPTURE_FIXTURES=tests/fixtures/windows cargo test --lib -- --ignored --exact process::win::tests::capture_process_fixture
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
| `if_table.bin` | 5 of the machine's rows (the counted adapter and four others), the count set to 5. In each row the interface and network GUIDs zeroed, the alias and description replaced by `Interface N` and `Network adapter N`, the hardware addresses by `02:00:..:0N`. |

The other files (PDH arrays of disks, processors and GPU memory;
`SystemProcessorPerformanceInformation`; `MEMORYSTATUSEX`; `PERFORMANCE_INFORMATION`;
`VOLUME_DISK_EXTENTS`) hold counters, sizes and process ids only and are unchanged.

### Hand-written inputs

Hardware this machine lacks is covered by inputs written in the tests from Microsoft's
documentation and marked "hand-written" there: an Intel GPU's engine names, more than 64
logical processors (processor groups), ACPI thermal zones, a SATA disk's descriptor, a driver
without a GPU temperature, a suspended process.
