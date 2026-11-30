# 0009. Own open voyage log format

Date: 2026-11-30 · Status: Accepted (decided by the project owner)

## Context
No external log format has to be matched.

## Decision
The voyage log is a directory per voyage holding:
- raw received sentences, one per line, prefixed with a UTC receive time stamp
  and the source name;
- JSON Lines for derived values, alerts and mariner actions.

GPX and CSV export are provided. The simulator records and replays the same format.

## Consequences
- Logs are readable with standard tools and diff cleanly.
- A replay of a real passage and of a simulated run work the same way.
