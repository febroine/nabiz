# Security

Nabiz runs as administrator after the optional CPU temperature setup, so security reports are very
welcome.

## Reporting a vulnerability

Please use GitHub's private reporting: **Security → Report a vulnerability** on
https://github.com/febroine/nabiz. Don't open a public issue for security problems.

## How elevation works

- The downloaded exe is never run as administrator. Setup copies it into `Program Files\Nabiz`
  (writable only by administrators) with an elevated Windows PowerShell from System32, and only that
  copy runs elevated.
- A scheduled task without triggers starts the installed copy with the highest privileges, so later
  starts need no prompt. It runs only `Program Files\Nabiz\nabiz.exe`.
- The PawnIO installer is downloaded over HTTPS into the same folder and run only if its SHA-256
  matches the value pinned in `src/setup.rs`.
- Only the two signed PawnIO modules embedded in the exe are loaded into the driver.
