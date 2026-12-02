# ADR 0010: An open portrayal library, with the IHO library on top

Status: accepted (Chris, 2026-12-02)

## Context

S-52 portrayal needs colour tables, look-up tables, symbols, line styles and
area patterns. The IHO publishes them as Annex A to S-52 (the Presentation
Library), sold on CD-ROM (500 € in 2026). Its files cannot go into an open
source repository, and an ECS anyone can download must draw charts without
them. Type approval later needs the official library.

## Decision

- Recdis ships its own open library in `crates/recdis-portrayal/library/`:
  colour tables, look-up tables and, later, symbols, written for Recdis
  from the published S-52 rules. Token, symbol and procedure names follow
  S-52 so the two libraries are interchangeable entry by entry. Nothing is
  copied from the IHO files.
- A user who owns the IHO library points Recdis at it; its entries are laid
  over the open ones (`Library::overlay`).
- No IHO Presentation Library file is ever committed.

## Consequences

The open library is not the S-52 Presentation Library: until the official
library is loaded, Recdis is an ECS whose portrayal follows S-52 rules but
not its exact symbols and colours. S-64 self-assessment is run with the
official library.
