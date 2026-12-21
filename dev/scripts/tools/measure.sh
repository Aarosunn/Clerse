#!/usr/bin/env bash
# Measured checks on a screenshot (1x or 2x of 1600x1000). Coordinates are given at 1x.
#   dev/scripts/tools/measure.sh <png> px <x> <y> <hex> [tolerance 0-255, default 6]   pixel colour at a point
#   dev/scripts/tools/measure.sh <png> regions <hex> [fuzz% default 3] [min area at 1x, default 30]
#       prints the connected regions of that colour (count, then one "WxH+X+Y area" per line, 1x units)
#   dev/scripts/tools/measure.sh <png> run <x> <y> <h|v>     length in 1x px of the same-colour run through a point
# Exit 1 when a px check fails; regions and run only print.
set -euo pipefail
png=${1:?png}; cmd=${2:?check}; shift 2
w=$(magick identify -format '%w' "$png"); s=$((w / 1600)); [ "$s" -ge 1 ] || s=1

hex_at() { magick "$png" -format "%[hex:u.p{$1,$2}]" info: | cut -c1-6; }

case "$cmd" in
  px)
    x=$1; y=$2; want=$(echo "${3#\#}" | tr a-f A-F); tol=${4:-6}
    got=$(hex_at $((x * s)) $((y * s)) | tr a-f A-F)
    d=0
    for i in 0 2 4; do
      a=$((16#${got:$i:2})); b=$((16#${want:$i:2})); e=$((a > b ? a - b : b - a)); [ "$e" -gt "$d" ] && d=$e
    done
    if [ "$d" -le "$tol" ]; then echo "ok   ($x,$y) #$got ~ #$want (Δ$d)"; else echo "FAIL ($x,$y) #$got != #$want (Δ$d)"; exit 1; fi
    ;;
  regions)
    hex=${1:?hex}; fuzz=${2:-3}; min=$(( ${3:-30} * s * s ))
    out=$(magick "$png" -alpha off -fuzz "$fuzz%" -fill white -opaque "#${hex#\#}" -fuzz 0 -fill black +opaque white \
      -define connected-components:verbose=true -define connected-components:area-threshold="$min" \
      -connected-components 8 null: | grep -E 'gray\(255\)|srgb\(255,255,255\)|white' || true)
    echo "regions: $(printf '%s' "$out" | grep -c . || true)"
    printf '%s\n' "$out" | awk -v s="$s" 'NF { split($2, g, /[x+]/); printf "  %dx%d+%d+%d area %d\n", g[1]/s, g[2]/s, g[3]/s, g[4]/s, $4/(s*s) }'
    ;;
  run)
    x=$(( $1 * s )); y=$(( $2 * s )); dir=$3
    if [ "$dir" = h ]; then crop="x1+0+$y"; at=$x; else crop="1x+$x+0"; at=$y; fi
    # One call: dump the row or column, then count equal neighbours around the point.
    magick "$png" -alpha off -crop "$crop" +repage -depth 8 txt:- | awk -v at="$at" -v s="$s" '
      NR > 1 { c[n++] = $3 }
      END {
        k = c[at]; len = 1
        for (i = at + 1; i < n && c[i] == k; i++) len++
        for (i = at - 1; i >= 0 && c[i] == k; i--) len++
        printf "run %s: %.1f px\n", k, len / s
      }'
    ;;
  *) echo "unknown check: $cmd" >&2; exit 2 ;;
esac
