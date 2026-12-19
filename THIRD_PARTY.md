# Third-party components

## PawnIO modules

`vendor/pawnio/AMDFamily17.bin` and `vendor/pawnio/IntelMSR.bin` are signed modules taken unmodified
from version **0.2.12** of [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) by namazso.
They are licensed under LGPL-2.1 (see `vendor/pawnio/COPYING`) and are embedded into the exe as-is
at build time.

- `release_0_2_12.zip` SHA-256: `09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d`
  (matches the digest on the GitHub release page)

The PawnIO driver itself is not part of Nabiz; on first-run setup the official `namazso.PawnIO`
package is installed through winget.

## Rust crates

- [`windows`](https://github.com/microsoft/windows-rs) — MIT / Apache-2.0
- [`embed-manifest`](https://crates.io/crates/embed-manifest) (build only) — MIT / Apache-2.0
