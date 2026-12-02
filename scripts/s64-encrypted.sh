#!/bin/bash
# Runs the S-64 encrypted (S-63) test data through a fresh chart library
# for each test. Every folder of a test that holds a PERMIT.TXT or an
# exchange set is imported in path order (weekly sets in date order), so
# permits install before the cells beside or below them.
#
#   scripts/s64-encrypted.sh <S-64_e3.0.2_ENC_Encrypted_TDS folder> [recdis-tools] [IHO.PUB]
#
# Cells are authenticated with the scheme administrator's public key: the
# IHO.PUB given, or by default the one in test 6a (the key most tests use).
#
# The S-64 test permits are issued for the published S-63 test hardware
# identifier 12345. The S-64 data is IHO copyright and is never committed.
set -eu
TDS=${1:?usage: s64-encrypted.sh <TDS folder> [recdis-tools]}
TOOLS=${2:-target/release/recdis-tools}
SA=${3:-$TDS/6 ENC Decryption/Test 6a/IHO.PUB}
case $SA in /*) ;; *) SA=$PWD/$SA ;; esac
case $TOOLS in /*) ;; *) TOOLS=$PWD/$TOOLS ;; esac
LIB=$(mktemp -d)
trap 'rm -rf "$LIB"' EXIT
cd "$TDS"
for t in */Test*; do
  [ -d "$t" ] || continue
  rm -rf "$LIB"
  echo
  echo "######## $t"
  # Weekly sets named "WKww_yy" go in date order, the rest in path order.
  mapfile -t sets < <( { find "$t" -type d -name ENC_ROOT -printf '%h\n'; find "$t" -name PERMIT.TXT -printf '%h\n'; } \
    | sort -u \
    | sed -E 's/^(.*WK([0-9]{2})_([0-9]{2}).*)$/\3\2\t\1/; t; s/^/0000\t/' \
    | sort -s -t$'\t' -k1,1 | cut -f2-)
  if [ ${#sets[@]} -eq 0 ]; then
    echo "   (no permits or exchange set: $(ls "$t" | tr '\n' ' '))"
    continue
  fi
  "$TOOLS" --hw-id 12345 --sa-key "$SA" import "$LIB" "${sets[@]}" || true
done
