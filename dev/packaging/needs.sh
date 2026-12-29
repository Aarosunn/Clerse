#!/usr/bin/env bash
# Report the glibc versions and shared libraries an ELF program needs.
# Usage: needs.sh [--at-most <version>] [--at-most=<version>] [--] <program>...
# Exit 0 if accepted, 1 if refused, or 2 for an invalid call or unreadable program.
# Test: dev/packaging/needs-test.sh
set -euo pipefail
export LC_ALL=C

ALLOWED_LIBS="libxcb.so.1 libxkbcommon.so.0 libxkbcommon-x11.so.0 libgcc_s.so.1 libc.so.6 libm.so.6 ld-linux-x86-64.so.2"

die() {
  printf '%s\n' "${1//$'\n'/\\n}" >&2
  exit 2
}

inspect_program() {
  local prog=$1 input=$1 info rc=0 rows
  local unreadable="cannot be read whole: $prog"
  [[ $input == /* ]] || input=./$input
  info=$(readelf -h -d -V --dyn-syms -W -- "$input" 2>&1) || rc=$?
  if [[ $rc != 0 && $'\n'$info != *$'\nELF Header:'* || $info == "readelf: Error: Not an ELF file"* ]]; then
    die "not an ELF program: $prog"
  fi
  [[ $rc == 0 && $'\n'$info != *$'\nreadelf: Error:'* ]] || die "$unreadable"

  rows=$(awk -v allowed_libs="$ALLOWED_LIBS" -v limit="$at_most" '
function version_key(version,    n, i, parts, key) {
    n = split(version, parts, ".")
    for (i = 1; i <= n; i++) sub(/^0+/, "", parts[i])
    while (n > 1 && parts[n] == "") n--
    for (i = 1; i <= n; i++) key = key (i > 1 ? "." : "") (parts[i] == "" ? "0" : parts[i])
    return key
}
BEGIN {
    n = split(allowed_libs, libs)
    for (i = 1; i <= n; i++) allowed[libs[i]] = 1
}
$1 == "Type:" { type = $2 }
$2 == "(NEEDED)" {
    lib = $0
    sub(/^.*Shared library: \[/, "", lib)
    sub(/\][[:space:]]*$/, "", lib)
    if (!(lib in allowed) && !(lib in needed)) print "lib", ++unlisted, "-", "-", lib
    needed[lib] = 1
}
$1 ~ /^[0-9]+:$/ && ($7 == "UND" || $4 == "OBJECT") &&
        $8 ~ /^[^@]+@GLIBC_/ && $9 ~ /^\([0-9]+\)$/ {
    split($8, symbol, "@")
    id = substr($9, 2, length($9) - 2)
    symbols[id, ++symbol_count[id]] = symbol[1]
}
$2 == "Name:" && $3 ~ /^GLIBC_/ && $(NF-1) == "Version:" {
    ids[++count] = $NF
    names[$NF] = $3
    flags = $0
    sub(/^.*Flags:[[:space:]]*/, "", flags)
    sub(/[[:space:]]+Version:.*$/, "", flags)
    strengths[$NF] = (flags ~ /(^|[^[:alnum:]_])WEAK([^[:alnum:]_]|$)/ ? "weak" : "firm")
}
END {
    if (type != "EXEC" && type != "DYN") exit 3
    if ("libc.so.6" in needed && !count) exit 4
    if (limit != "") print "firm", version_key(limit), "limit"
    for (i = 1; i <= count; i++) {
        id = ids[i]
        name = names[id]
        kind = strengths[id]
        version = name
        tag = ""
        if (name == "GLIBC_ABI_DT_RELR") {
            version = "2.36"
            tag = name
        } else if (name ~ /^GLIBC_[0-9]+(\.[0-9]+)*$/) version = substr(name, 7)
        else {
            kind = "unknown"
            if (!(name in unknown)) unknown[name] = i
        }
        key = (kind == "unknown" ? unknown[name] : version_key(version))
        row = kind " " key " " version
        print row, "need"
        for (j = 1; j <= symbol_count[id]; j++) print row, "symbol", symbols[id, j]
        if (tag != "") print row, "tag", tag
    }
}' <<<"$info" 2>&1) || rc=$?
  case $rc in
    0) ;;
    3) die "not an ELF program: $prog" ;;
    *) die "$unreadable" ;;
  esac
  rows=$(sort -u -k1,1 -k2,2V -k3,3 -k4,4 -k5 <<<"$rows" 2>&1) || die "$unreadable"

  local kind _key version part name id firm= weak= libs= over=0 failed=0
  local -a refused=() unknown=()
  local -A symbols=()
  while read -r kind _key version part name; do
    case $kind in
      firm)
        if [[ $version == limit ]]; then over=1; continue; fi
        firm=$version
        if [[ $over == 1 && $part == need ]]; then refused+=("$version"); fi ;;
      weak) weak=$version ;;
      unknown) if [[ $part == need ]]; then unknown+=("$version"); fi ;;
      lib) libs+=" $name"; continue ;;
      '') continue ;;
    esac
    id=$kind/$version
    if [[ -n $name ]]; then symbols[$id]=${symbols[$id]:+"${symbols[$id]} "}$name; fi
  done <<<"$rows"

  if [[ -n $firm ]]; then printf '%s: glibc %s (%s)\n' "$prog" "$firm" "${symbols[firm/$firm]:-no symbols}"
  else printf '%s: glibc none\n' "$prog"; fi
  if [[ -n $weak ]]; then printf '  weak: glibc %s (%s)\n' "$weak" "${symbols[weak/$weak]:-no symbols}"; fi
  for version in "${refused[@]}"; do
    printf '  fail: needs glibc %s (> %s): %s\n' "$version" "$at_most" "${symbols[firm/$version]:-no symbols}"
    failed=1
  done
  for version in "${unknown[@]}"; do
    name=${symbols[unknown/$version]:-}
    printf '  fail: unknown glibc need %s%s\n' "$version" "${name:+ ($name)}"
    failed=1
  done
  if [[ -n $libs ]]; then
    printf '  fail: unlisted libraries:%s\n' "$libs"
    failed=1
  fi
  return "$failed"
}

at_most=
programs=()
while (( $# )); do
  case $1 in
    --at-most|--at-most=*)
      [[ -z $at_most ]] || die "duplicate --at-most"
      if [[ $1 == --at-most ]]; then
        (( $# >= 2 )) || die "missing version after --at-most"
        shift
        at_most=$1
      else at_most=${1#*=}; fi
      [[ $at_most =~ ^[0-9]+(\.[0-9]+)*$ ]] || die "invalid version: $at_most" ;;
    --) shift; programs+=("$@"); break ;;
    -*) die "unknown option: $1" ;;
    *) programs+=("$1") ;;
  esac
  shift
done

(( ${#programs[@]} )) || die "usage: needs.sh [--at-most <version>] <program>..."
command -v readelf >/dev/null 2>&1 || die "readelf not found"

for prog in "${programs[@]}"; do
  [[ -e $prog ]] || die "missing file: $prog"
  [[ -f $prog && -r $prog ]] || die "not a readable file: $prog"
done

all_out=
overall=0
for prog in "${programs[@]}"; do
  rc=0
  out=$(inspect_program "$prog") || rc=$?
  if (( rc == 2 )); then exit 2; fi
  if (( rc != 0 )); then overall=1; fi
  all_out="${all_out:+$all_out$'\n'}$out"
done

printf '%s\n' "$all_out"
exit "$overall"
