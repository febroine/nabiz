# Changelog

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
