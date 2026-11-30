# 0004. One product-neutral feature model for S-57 and S-101

Date: 2026-11-30 · Status: Accepted

## Context
S-57 ENCs are in service today; S-101 (S-100 family) is coming in. Two engines
would double the work and the approval evidence.

## Decision
Readers convert their product into one model in `recdis-model`, shaped after
the S-100 General Feature Model (feature types, attributes, spatial parts,
relations). Portrayal and route checking read only this model.

## Consequences
- S-101 support is a new reader plus a second portrayal engine, not a rewrite.
- S-57 object classes are mapped through catalogue data files, not hard-coded.
