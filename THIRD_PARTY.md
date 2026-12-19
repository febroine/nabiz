# Third-party components

## PawnIO modules

`vendor/pawnio/AMDFamily17.bin` and `vendor/pawnio/IntelMSR.bin` are signed modules taken unmodified
from version **0.2.12** of [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) by namazso.
They are licensed under LGPL-2.1 (see `vendor/pawnio/COPYING`) and are embedded into the exe as-is
at build time.

- `release_0_2_12.zip` SHA-256: `09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d`
  (matches the digest on the GitHub release page)

The PawnIO driver itself is not part of Nabiz. If it isn't installed, first-run setup downloads the
official signed installer and runs it only if its SHA-256 matches the pinned value:

- `https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe`
- SHA-256: `1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032`

## Rust crates

- [`windows`](https://github.com/microsoft/windows-rs) — MIT / Apache-2.0
- [`embed-manifest`](https://crates.io/crates/embed-manifest) (build only) — MIT / Apache-2.0
