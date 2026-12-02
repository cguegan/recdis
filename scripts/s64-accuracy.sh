#!/bin/bash
# Checks Recdis's rhumb line and geodesic calculations against the S-64
# section 4.6 accuracy tests. The two test documents (Word .doc) are
# converted to text with LibreOffice, then compared point by point.
#
#   scripts/s64-accuracy.sh <S-64_e3.0.2_ENC_Unencrypted_TDS folder> [recdis-tools]
#
# The S-64 data is IHO copyright and is never committed.
set -eu
TDS=${1:?usage: s64-accuracy.sh <TDS folder> [recdis-tools]}
TOOLS=${2:-target/release/recdis-tools}
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
cp "$TDS/4.6 Accuracy/"*.doc "$OUT/"
(cd "$OUT" && soffice --headless --convert-to txt:Text ./*.doc >/dev/null)
"$TOOLS" accuracy "$OUT"/*.txt
