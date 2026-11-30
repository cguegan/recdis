# 0005. wgpu renderer with an egui shell

Date: 2026-11-30 · Status: Accepted

## Context
The chart needs fast GPU drawing on Metal, Vulkan and DX12, and a headless mode
for automated S-64 tests. Panels and settings need a productive UI toolkit.

## Decision
- `recdis-portrayal` produces a toolkit-free display list from S-52 rules.
- `recdis-render` draws the display list with `wgpu`, windowed or headless.
- The application shell uses `egui` via `eframe`; the chart is drawn in an egui
  paint callback.
- IEC 62288 sizes and colours live in `recdis-ui-spec`, not in the toolkit.

## Consequences
- The display list can be hashed and compared in tests.
- Slint or iced remain options for a certified UI; only layer 4 changes.
