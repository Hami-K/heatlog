# How it works

[Back to the README](../README.md)

- **GPU** - NVIDIA through NVML (the library behind `nvidia-smi`):
  temperature, core/memory clocks, utilisation, power draw, VRAM, and the
  driver's own throttle reasons (thermal limit, power cap, ...). Intel and
  AMD through Windows' GPU performance counters and `D3DKMT` adapter
  queries: utilisation and memory, matched to each adapter by its LUID the
  way Task Manager does it, and whatever else the driver fills in.
- **CPU clocks** - Windows' "Processor Information" performance counters, per
  core: percent-of-base-clock times each core's base frequency, the same
  calculation Task Manager shows. CPU usage and RAM come from the same
  counters via the `sysinfo` crate.
- **CPU temperature and fans** - the CPU's own registers through the PawnIO
  driver when heatlog is elevated and the driver has been checked
  (`IA32_PACKAGE_THERM_STATUS` and `IA32_THERM_STATUS` against Tjmax on
  Intel, Tctl on AMD), otherwise LibreHardwareMonitor's web server or
  HWiNFO's shared memory, as described above. Fans always come from one of
  the apps. Degraded to "unavailable" rather than guessed.
- **Power source and mode** - `GetSystemPowerStatus` for mains or battery,
  and the Windows power mode (`PowerGetEffectiveOverlayScheme`, falling back
  to the active power plan), recorded with every sample so a report can see
  a charger come out mid-session.
- **Possible causes** - the busiest processes during a session's slow
  moments, what the driver reported, and how the machine was being powered,
  turned into plain suggestions. Process names never leave the PC.
- **Reports** - averages, peaks with timestamps, and consecutive throttled
  samples grouped into episodes per reason. CPU throttling is a clearly
  labelled estimate (sustained high load with clocks well below the session's
  own loaded baseline), because Windows exposes no direct signal.

## Build from source

Requires the Rust toolchain (MSVC) and Windows 10/11:

```
git clone https://github.com/Hami-K/heatlog
cd heatlog
cargo build --release
```

The app is `target\release\heatlog.exe`. `heatlog-cli.exe` beside it is
not a command line tool (that was removed in v0.6.1) but a placeholder that
v0.6.0's updater and uninstaller need. Building the installer additionally needs
[Inno Setup 6](https://jrsoftware.org/isinfo.php):

```
ISCC.exe /DAppVersion=0.5.1 installer\heatlog.iss
```

## How this was built

heatlog was written with an AI assistant (Claude) doing most of the typing,
directed, reviewed and tested by me. That shows up in the code in ways worth
being upfront about: the comments are unusually thorough, and the commit
messages explain reasoning at length.

What it does not change is how the numbers got here. Every figure quoted in
this README - overhead percentages, the GPU comparisons against Task
Manager, the PawnIO readings checked against LibreHardwareMonitor - was
measured on real hardware, and anything that could not be verified says so,
in the app and in the release notes. Where a reading cannot be trusted,
heatlog reports "not reported" rather than a number.
