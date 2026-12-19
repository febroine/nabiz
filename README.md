# Nabiz: lightweight Windows 11 taskbar system monitor

**English** · [Türkçe](README.tr.md)

Show **CPU temperature, GPU temperature, SSD temperature**, CPU / GPU / RAM usage and
**live network speed** right on the Windows 11 taskbar, in the empty corner left of the centered icons.
A native Rust app: ~13 MB of RAM, practically 0% CPU, no Electron, no .NET, no telemetry.
An alternative to TrafficMonitor, NetSpeedMonitor or a HWiNFO tray setup.

![Nabiz on the Windows 11 taskbar: CPU 70°, GPU 43°, RAM, SSD 33° and network speed](docs/strip.png)

The name comes from Turkish *nabız* (pronounced "nah-buz"), meaning "pulse".

## Why?

- **Light:** a single ~500 KB Rust executable. Measured load: about 0.01% of a 16-thread CPU and
  ~13 MB of private memory. It redraws only when a visible number changes, stops sampling while the
  screen is off and marks itself as an efficiency-mode (EcoQoS) process.
- **Looks native:** two rows in the same rhythm as the clock, Segoe UI Variable, light / dark theme
  colors. Temperatures turn orange at 80° and red at 90° (SSD: 65° / 75°).
- **Three styles:** two rows + level bar (default), plain text, sparklines. Right-click → Style.
- **Detail card on hover:** the last two minutes as graphs, CPU and GPU names, video memory,
  memory amount, SSD model. The card is as wide as the strip on the taskbar.
- **Turkish and English:** follows the Windows display language; right-click → Language to change it.
- **Clean uninstall:** right-click → Uninstall… removes the autostart entry, the scheduled task, the
  Program Files copy and the settings.

## Usage

Run `nabiz.exe`. Left-click opens Task Manager, right-click opens the settings.

### CPU temperature

On Windows the CPU temperature can only be read with a kernel driver. Nabiz uses
[PawnIO](https://pawnio.eu), a signed, open-source driver also used by LibreHardwareMonitor and FanControl.

On first start Nabiz asks for administrator permission **once** (a single UAC prompt) and then:

1. installs PawnIO from its official winget package, if it isn't installed yet,
2. copies itself to `Program Files\Nabiz` (a folder ordinary programs can't modify),
3. creates a scheduled task that starts that copy as administrator without a prompt,
4. turns on "Start with Windows".

After that Nabiz starts with no prompts. If you decline the UAC prompt, Nabiz won't ask again for
the same version and simply runs without CPU temperature.

Supported processors: Intel Core (via MSR) and AMD Ryzen / Zen family (via SMN).

### GPU

Only Windows' own interfaces are used, so it works with any vendor and loads no extra libraries:

- **Which card:** DXGI (the hardware adapter with the most dedicated memory).
- **Temperature:** D3DKMT adapter performance data, when the driver reports it (WDDM 2.4+).
- **Usage and video memory:** Windows' GPU performance counters, computed like Task Manager
  (the busiest engine).

### SSD temperature

Read from the SMART / health log of the disk Windows is installed on (NVMe), or Windows' generic
storage temperature query for other disks. No driver or administrator permission needed. Read every
10 seconds so the drive can stay in its power-saving states.

## Building

```
cargo build --release
```

Stable Rust; builds with the `x86_64-pc-windows-gnu` or `-msvc` targets.

Start with the `NABIZ_LOG=1` environment variable to write a log to `%TEMP%\nabiz.log`.

## Known limitations

- Vertical taskbars and taskbars on secondary monitors aren't supported yet.
- If the taskbar icons are left-aligned, the strip moves to the left of the notification area.

## License

MIT, see [LICENSE](LICENSE). The embedded PawnIO modules are LGPL-2.1, see [THIRD_PARTY.md](THIRD_PARTY.md).
