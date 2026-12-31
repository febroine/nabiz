# Changelog

## 0.1.1

- New setting **Show on all displays**: shows the strip on the taskbars of your other displays too (off by default)
- Fixed the right-click menu opening by itself every time Windows starts when CPU temperature is enabled ([#1](https://github.com/febroine/nabiz/issues/1))
- With CPU temperature enabled, starting Nabiz again while it's running opens its menu right away instead of after about 6 seconds

## 0.1.0

First release.

- Taskbar strip with CPU, GPU and RAM usage, CPU / GPU / SSD temperature and live network speed
- Three styles: two rows + bar, plain text, sparklines
- Detail card on hover with graphs of the last 60 readings
- CPU temperature through the PawnIO driver (Intel MSR, AMD Ryzen SMN), set up with one UAC prompt
- GPU through Windows APIs only (DXGI, D3DKMT, performance counters), any vendor
- NVMe / generic SSD temperature without admin rights
- English and Turkish
- Uninstall from the menu
