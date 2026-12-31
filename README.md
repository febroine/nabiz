<div align="center">

# Nabiz

**A lightweight system monitor that lives on the Windows 11 taskbar.**<br>
CPU, GPU & SSD temperature · CPU / GPU / RAM usage · live network speed

[![Latest release](https://img.shields.io/github/v/release/febroine/nabiz?label=release&color=4FD1C5)](https://github.com/febroine/nabiz/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/febroine/nabiz/total?color=4FD1C5)](https://github.com/febroine/nabiz/releases)
[![Windows 11](https://img.shields.io/badge/Windows-11-0078D4?logo=windows11&logoColor=white)](#requirements)
[![Rust](https://img.shields.io/badge/made%20with-Rust-B7410E?logo=rust&logoColor=white)](#building-from-source)
[![License: MIT](https://img.shields.io/github/license/febroine/nabiz?color=555)](LICENSE)

**English** · [Türkçe](README.tr.md)

<a href="https://github.com/febroine/nabiz/releases/latest/download/nabiz.exe"><img alt="Download nabiz.exe" src="https://img.shields.io/badge/Download-nabiz.exe-2EA043?style=for-the-badge&logo=github&logoColor=white"></a>

<sub>One ~540 KB file · no installer · ~13 MB RAM · ~0% CPU</sub>

<br>

<img src="docs/card-en.png" alt="Nabiz on the Windows 11 taskbar with its detail card open: CPU, GPU, storage, memory and network" width="360">

</div>

<br>

Nabiz puts your PC's vitals in the empty corner to the left of the centered taskbar icons, where
they're always in sight but never in the way. It's a native Rust app with no Electron, no .NET, no
background services and no telemetry: a lightweight alternative to TrafficMonitor, NetSpeedMonitor or
a HWiNFO tray setup.

> The name comes from the Turkish *nabız* (pronounced "nah-buz"), meaning "pulse".

## Contents

- [Highlights](#highlights)
- [Get started](#get-started)
- [Styles](#styles)
- [What it measures](#what-it-measures)
- [Settings](#settings)
- [FAQ](#faq)
- [Uninstall](#uninstall)
- [Building from source](#building-from-source)

## Highlights

- 🪶 **Truly light**<br>~0.01% of a 16-thread CPU and ~13 MB of private memory, measured. Redraws only when a visible number changes, pauses while the screen is off or a full-screen app runs, and runs as an efficiency-mode (EcoQoS) process.
- 🌡️ **Temperatures included**<br>CPU (Intel & AMD Ryzen), GPU (any vendor) and NVMe SSD temperatures. Values turn orange and then red as they heat up.
- 🎨 **Looks like part of Windows**<br>Segoe UI Variable, the clock's two-row rhythm, light and dark theme colors, three styles to choose from.
- 🔎 **Detail card on hover**<br>Graphs of the last 60 readings, CPU and GPU model, video memory, memory in GB, SSD model.
- 🌍 **English & Turkish**<br>Follows the Windows display language; switch any time from the menu.
- 🧹 **Leaves nothing behind**<br>*Uninstall…* in the menu removes the autostart entry, the scheduled task, the installed copy and the settings.

## Get started

### Requirements

- Windows 11 (x64) with the taskbar at the bottom and its icons centered
- For CPU temperature: an Intel Core or AMD Ryzen (Zen) processor and an administrator account

### First run

1. **[Download `nabiz.exe`](https://github.com/febroine/nabiz/releases/latest/download/nabiz.exe)** and run it.
   No installation needed: the strip appears on the taskbar right away.
2. Windows may show **"Windows protected your PC"** because the exe isn't code-signed yet. Click
   **More info → Run anyway**. You can check the file against the SHA-256 on the release page first.
3. Nabiz then offers to set up **CPU temperature**. If you agree and approve the single UAC prompt, it:
   - copies itself to `C:\Program Files\Nabiz`, a folder ordinary programs can't modify,
   - installs the signed, open-source [PawnIO](https://pawnio.eu) driver if it isn't there yet,
   - adds a scheduled task that starts Nabiz as administrator **without asking again**,
   - turns on *Start with Windows* (you can turn it off in the menu).

   Choose **No** and Nabiz keeps working without CPU temperature. You can enable it later from the menu.

**Mouse:** hover over the strip for the detail card · left-click opens Task Manager · right-click opens the menu.

## Styles

Right-click → **Style**.

| Two rows + bar (default) | Plain text | Sparklines |
|:---:|:---:|:---:|
| <img src="docs/style-tworow.png" alt="Two rows with a level bar" width="270"> | <img src="docs/style-plain.png" alt="Plain text" width="270"> | <img src="docs/style-graphs.png" alt="Sparklines" width="270"> |
| Value on top, label and temperature below, a thin level bar on the left | The most compact: one line per metric | A small graph behind each value |

## What it measures

| Metric | Source | Admin? |
|---|---|:---:|
| CPU usage | Windows system times | No |
| CPU temperature | [PawnIO](https://pawnio.eu) driver: Intel MSR, AMD SMN (Ryzen / Zen) | Yes, set up once |
| GPU usage & video memory | Windows GPU performance counters, computed like Task Manager | No |
| GPU temperature | D3DKMT adapter data, when the driver reports it (WDDM 2.4+) | No |
| Memory | Windows memory status | No |
| SSD temperature | NVMe health log of the Windows drive; generic storage query for other disks | No |
| Network speed | Byte counters of physical network adapters (VPN and virtual adapters are skipped) | No |

Temperature colors: CPU and GPU turn orange at 80 °C and red at 90 °C; SSD at 65 °C and 75 °C.

## Settings

Everything is in the right-click menu and saved under `HKCU\Software\Nabiz`:

- **Style**: two rows + bar, plain text, sparklines
- **Show**: processor, graphics card, memory, SSD temperature, network speed
- **Update interval**: 1, 2 or 5 seconds
- **Show CPU temperature** / **Enable CPU temperature…**
- **Start with Windows**
- **Show on all displays**: also adds the strip to the taskbars of your other displays (off by default); while there is more than one strip, Nabiz keeps updating during full-screen apps
- **Language**: automatic, Türkçe, English

## FAQ

<details>
<summary><b>Why does CPU temperature need administrator rights and a driver?</b></summary>
<br>
Windows has no public API for CPU temperature. The sensor registers can only be read from kernel
mode, so every monitor (HWiNFO, LibreHardwareMonitor, FanControl…) uses a driver. Nabiz uses PawnIO,
a signed open-source driver that only runs small signed modules; Nabiz embeds two of them, one for
Intel and one for AMD, and can only do what those allow. Opening the driver needs administrator
rights, which is why a scheduled task starts Nabiz elevated without a prompt after the one-time setup.
</details>

<details>
<summary><b>Is the PawnIO download safe?</b></summary>
<br>
Setup downloads the official installer from PawnIO's GitHub releases over HTTPS into the admin-only
<code>Program Files\Nabiz</code> folder and runs it only if its SHA-256 matches the value pinned in
the source code. The pinned URL and hash are listed in <a href="THIRD_PARTY.md">THIRD_PARTY.md</a>.
</details>

<details>
<summary><b>The strip doesn't show up, or it's in a different place.</b></summary>
<br>
Nabiz uses the empty space left of the centered icons. With many open apps, or with left-aligned
icons, it moves next to the notification area instead. For other displays, turn on <b>Show on all
displays</b> in the menu; Windows must show its taskbar there too (Settings → Personalization →
Taskbar → Taskbar behaviors). Vertical taskbars aren't supported yet. If there's no room on either side, the strip hides until apps are
closed rather than cover their buttons. Running <code>nabiz.exe</code> again while it's running opens
its menu at the mouse pointer, so the settings are always reachable.
</details>

<details>
<summary><b>The GPU temperature or SSD temperature is missing.</b></summary>
<br>
GPU temperature appears only if the graphics driver reports it to Windows (most current NVIDIA, AMD
and Intel drivers do). SSD temperature is read from the drive Windows is installed on; some USB
enclosures and RAID controllers don't pass it through. The menu greys out what can't be read.
</details>

<details>
<summary><b>How do I update?</b></summary>
<br>
Download the new <code>nabiz.exe</code> and run it. It replaces the running copy and, if CPU
temperature is set up, offers to update the installed copy (one UAC prompt).
</details>

<details>
<summary><b>Something isn't right. How do I get a log?</b></summary>
<br>
Set the environment variable <code>NABIZ_LOG=1</code> and start Nabiz: it writes
<code>%TEMP%\nabiz.log</code>. Please attach it to a <a href="https://github.com/febroine/nabiz/issues">GitHub issue</a>.
</details>

## Uninstall

Right-click → **Uninstall…**. This removes the autostart entry, the scheduled task, the
`Program Files\Nabiz` copy and the settings, then closes Nabiz. Delete the `nabiz.exe` you downloaded
afterwards.

PawnIO is a separate program that other tools may use too. If nothing else needs it, remove it from
**Settings → Apps → Installed apps**.

## Building from source

```sh
cargo build --release
```

Stable Rust, `x86_64-pc-windows-msvc` or `x86_64-pc-windows-gnu`. The exe ends up in
`target/release/nabiz.exe`. Run the tests with `cargo test --release`.

## License

MIT, see [LICENSE](LICENSE). The embedded PawnIO modules are LGPL-2.1, see [THIRD_PARTY.md](THIRD_PARTY.md).
