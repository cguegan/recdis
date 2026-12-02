# 0006. S-63 decryption as a separate closed provider

Date: 2026-11-30 · Status: Accepted

## Context
S-63 decryption needs a manufacturer key (M_KEY) under an IHO agreement. It must
stay secret, so it cannot be in open source code.

## Decision
- `recdis-protection` (open) defines the `CellDecryptor` trait and ships
  `UnencryptedOnly`, which passes plain cells and refuses encrypted ones.
- An approved build adds a closed provider running as its own process, reached
  over a local socket with versioned, length-prefixed messages.
- S-63 signature checks use the public IHO key and stay in open code.

## Consequences
- The key never enters the main process or the open repository.
- The same door serves the S-100 Part 15 protection scheme later.

## Addendum, 2026-12-02: the S-63 algorithms are open

Only the M_KEY (and the HW_ID it yields) is secret. The rest of S-63 is
published: cell permits, cell keys, Blowfish decryption of the zipped cell,
and the CRC of the decrypted cell. `recdis-s63` implements that part in
open code. An approved build runs it inside the closed provider process,
which adds the M_KEY and keeps the HW_ID, so neither enters the main
process. Open builds can pass a HW_ID directly, which the S-64 test data
needs: its permits are issued for the published S-63 test HW_ID `12345`.
