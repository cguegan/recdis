#!/bin/sh
# Runs the S-64 ENC loading tests (section 2) through a fresh chart library
# for each test, in the order the tests load the exchange sets.
#
#   scripts/s64-loading.sh <S-64_e3.0.2_ENC_Unencrypted_TDS folder> [recdis-tools]
#
# The S-64 test data is IHO copyright and is never committed: point this at
# your own copy (see docs/test-data.md).
set -eu
TDS=${1:?usage: s64-loading.sh <TDS folder> [recdis-tools]}
TOOLS=${2:-target/release/recdis-tools}
LIB=$(mktemp -d)
trap 'rm -rf "$LIB"' EXIT
cd "$TDS"
run() {
  echo
  echo "######## $1"
  shift
  rm -rf "$LIB"
  "$TOOLS" import "$LIB" "$@"
}
run "2.1.1 Power up" "2.1.1 Power Up"
run "2.1.5 Loading corrupt data" "2.1.5 Loading Corrupt Data"
run "2.2.1 Corrupt update" "2.1.1 Power Up" "2.2.1 Corrupt Update"
run "2.2.2 Loading of updates" "2.1.1 Power Up" "2.2.2 Loading of Updates"
S="2.2.3 Loading of Invalid Sequence"
run "2.2.3 Invalid sequence (001, 002, 004, then 003, 004, 005)" "2.1.1 Power Up" \
  "$S/001" "$S/002" "$S/004" "$S/003" "$S/004" "$S/005"
run "2.2.4 / 2.2.5 New edition, old update, new update" "2.1.1 Power Up" \
  "2.2.5 Good Base Cells" "2.2.5 Old Update" "2.2.4 Loading of New Update"
R="2.2.6 Re-issue"
run "2.2.6 Re-issue (001, re-issue to 003, then 004)" "2.1.1 Power Up" \
  "$R/GB5X01SW_001" "$R/GB5X01SW_RE-ISSUE" "$R/GB5X01SW_001" "$R/GB5X01SW_004"
run "2.2.7 Cancellation" "2.1.1 Power Up" "2.2.7 Cancellation"
