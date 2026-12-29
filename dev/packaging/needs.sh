#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

ALLOWED_LIBS="libxcb.so.1 libxkbcommon.so.0 libxkbcommon-x11.so.0 libgcc_s.so.1 libc.so.6 libm.so.6 ld-linux-x86-64.so.2"

die() {
  printf '%s\n' "$1" >&2
  exit 2
}

is_version() {
  [[ $1 =~ ^[0-9]+(\.[0-9]+)*$ ]]
}

inspect_program() {
  local prog="$1"
  local info
  local rc=0
  info=$(readelf -h -d -V --dyn-syms -W "$prog" 2>&1) || rc=$?
  [ "$rc" -eq 0 ] || die "not an ELF program: $prog"
  NEED_PROG="$prog" NEED_AT_MOST="$at_most" NEED_ALLOWED="$ALLOWED_LIBS" awk '
function ver_cmp(a, b,    pa, pb, na, nb, n, i, va, vb) {
    na = split(a, pa, ".")
    nb = split(b, pb, ".")
    n = (na > nb ? na : nb)
    for (i = 1; i <= n; i++) {
        va = (i <= na ? pa[i] + 0 : 0)
        vb = (i <= nb ? pb[i] + 0 : 0)
        if (va < vb) return -1
        if (va > vb) return 1
    }
    return 0
}

function add_word(arr, key, word,    cur) {
    if (word == "") return
    if ((key, word) in seen_kw) return
    seen_kw[key, word] = 1
    cur = arr[key]
    arr[key] = (cur == "" ? word : cur " " word)
}

function sort_words(str,    n, a, i, j, tmp, out) {
    if (str == "") return ""
    n = split(str, a, " ")
    for (i = 2; i <= n; i++) {
        tmp = a[i]
        j = i - 1
        while (j >= 1 && a[j] > tmp) {
            a[j + 1] = a[j]
            j--
        }
        a[j + 1] = tmp
    }
    out = a[1]
    for (i = 2; i <= n; i++) out = out " " a[i]
    return out
}

function desc_for(ver, syms_arr, tags_arr,    s, t) {
    s = sort_words(syms_arr[ver])
    t = sort_words(tags_arr[ver])
    if (s != "" && t != "") return s " " t
    if (s != "") return s
    if (t != "") return t
    return "no symbols"
}

BEGIN {
    prog = ENVIRON["NEED_PROG"]
    at_most = ENVIRON["NEED_AT_MOST"]
    n_allowed = split(ENVIRON["NEED_ALLOWED"], al_arr, " ")
    for (i = 1; i <= n_allowed; i++) {
        if (al_arr[i] != "") allowed[al_arr[i]] = 1
    }
    abi_ver["GLIBC_ABI_DT_RELR"] = "2.36"
    abi_ver["GLIBC_ABI_DT_X86_64_PLT"] = "2.42"
    abi_ver["GLIBC_ABI_GNU2_TLS"] = "2.42"
    section = ""
    saw_ehdr = 0
    saw_any = 0
    elf_type = ""
    unlisted_count = 0
    ver_rec_count = 0
    sym_rec_count = 0
    unknown_count = 0
}

/^[[:space:]]*$/ {
    section = ""
    next
}

/^ELF Header:/ {
    section = "ehdr"
    saw_ehdr = 1
    saw_any = 1
    next
}

/^Dynamic section / {
    section = "dyn"
    saw_any = 1
    next
}

/^Symbol table .*\.dynsym/ {
    section = "dynsym"
    saw_any = 1
    next
}

/^Version symbols section / {
    section = "versym"
    saw_any = 1
    next
}

/^Version definition section / {
    section = "verdef"
    saw_any = 1
    next
}

/^Version needs section / {
    section = "verneed"
    saw_any = 1
    next
}

/^There is no dynamic section/ || /^No version information found/ {
    section = ""
    saw_any = 1
    next
}

section == "ehdr" && $1 == "Type:" {
    elf_type = $2
    next
}

section == "dyn" && /\(NEEDED\)/ {
    if (match($0, /\[[^\]]+\]/)) {
        lib = substr($0, RSTART + 1, RLENGTH - 2)
        if (!(lib in allowed) && !(lib in seen_unlisted)) {
            seen_unlisted[lib] = 1
            unlisted[++unlisted_count] = lib
        }
    }
    next
}

section == "verneed" && /[[:space:]]Name:[[:space:]]/ {
    vname = $0
    sub(/.*Name:[[:space:]]+/, "", vname)
    sub(/[[:space:]].*/, "", vname)
    if (vname ~ /^GLIBC_/) {
        vflags = $0
        sub(/.*Flags:[[:space:]]+/, "", vflags)
        sub(/[[:space:]]+Version:.*/, "", vflags)
        vidx = $0
        sub(/.*Version:[[:space:]]+/, "", vidx)
        sub(/[[:space:]].*/, "", vidx)
        is_weak = (vflags ~ /(^|[^A-Za-z0-9_])WEAK([^A-Za-z0-9_]|$)/) ? 1 : 0
        ver_rec_count++
        vr_name[ver_rec_count] = vname
        vr_weak[ver_rec_count] = is_weak
        vr_idx[ver_rec_count] = vidx
        if (vidx ~ /^[0-9]+$/) {
            vidx_to_rec[vidx] = ver_rec_count
        }
        if (!(vname in vname_to_rec)) {
            vname_to_rec[vname] = ver_rec_count
        }
    }
    next
}

section == "dynsym" && /^[[:space:]]*[0-9]+:/ && ($7 == "UND" || $4 == "OBJECT") && !/@@GLIBC_/ {
    if (match($0, /[^[:space:]@]+@GLIBC_[A-Za-z0-9_.]+/)) {
        full = substr($0, RSTART, RLENGTH)
        rest = substr($0, RSTART + RLENGTH)
        at_pos = index(full, "@")
        sname = substr(full, 1, at_pos - 1)
        sver = substr(full, at_pos + 1)
        sidx = ""
        if (match(rest, /^[[:space:]]*\([0-9]+\)/)) {
            sidx = substr(rest, RSTART, RLENGTH)
            gsub(/[^0-9]/, "", sidx)
        }
        sym_rec_count++
        sr_name[sym_rec_count] = sname
        sr_ver[sym_rec_count] = sver
        sr_idx[sym_rec_count] = sidx
    }
    next
}

END {
    if (!saw_any || (saw_ehdr && elf_type != "EXEC" && elf_type != "DYN")) {
        printf "not an ELF program: %s\n", prog > "/dev/stderr"
        exit 2
    }

    for (r = 1; r <= ver_rec_count; r++) {
        vname = vr_name[r]
        if (vname ~ /^GLIBC_[0-9]+(\.[0-9]+)*$/) {
            vnum = substr(vname, 7)
            vr_num[r] = vnum
            if (vr_weak[r]) {
                weak_vers[vnum] = 1
            } else {
                firm_vers[vnum] = 1
            }
        } else if (vname in abi_ver) {
            vnum = abi_ver[vname]
            vr_num[r] = vnum
            if (vr_weak[r]) {
                weak_vers[vnum] = 1
                add_word(weak_tags, vnum, vname)
            } else {
                firm_vers[vnum] = 1
                add_word(firm_tags, vnum, vname)
            }
        } else {
            vr_unknown[r] = 1
            if (!(vname in seen_unknown)) {
                seen_unknown[vname] = 1
                unknown_list[++unknown_count] = vname
            }
        }
    }

    for (i = 1; i <= sym_rec_count; i++) {
        r = 0
        if (sr_idx[i] != "" && (sr_idx[i] in vidx_to_rec)) {
            r = vidx_to_rec[sr_idx[i]]
        } else if (sr_ver[i] in vname_to_rec) {
            r = vname_to_rec[sr_ver[i]]
        }
        if (r > 0) {
            if (vr_unknown[r]) {
                add_word(unknown_syms, vr_name[r], sr_name[i])
            } else if (vr_weak[r]) {
                add_word(weak_syms, vr_num[r], sr_name[i])
            } else {
                add_word(firm_syms, vr_num[r], sr_name[i])
            }
        } else {
            vname = sr_ver[i]
            if (vname ~ /^GLIBC_[0-9]+(\.[0-9]+)*$/) {
                vnum = substr(vname, 7)
                firm_vers[vnum] = 1
                add_word(firm_syms, vnum, sr_name[i])
            } else if (vname in abi_ver) {
                vnum = abi_ver[vname]
                firm_vers[vnum] = 1
                add_word(firm_syms, vnum, sr_name[i])
                add_word(firm_tags, vnum, vname)
            } else {
                if (!(vname in seen_unknown)) {
                    seen_unknown[vname] = 1
                    unknown_list[++unknown_count] = vname
                }
                add_word(unknown_syms, vname, sr_name[i])
            }
        }
    }

    max_firm = ""
    for (v in firm_vers) {
        if (max_firm == "" || ver_cmp(v, max_firm) > 0) max_firm = v
    }
    max_weak = ""
    for (v in weak_vers) {
        if (max_weak == "" || ver_cmp(v, max_weak) > 0) max_weak = v
    }

    if (max_firm != "") {
        printf "%s: glibc %s (%s)\n", prog, max_firm, desc_for(max_firm, firm_syms, firm_tags)
    } else {
        printf "%s: glibc none\n", prog
    }
    if (max_weak != "") {
        printf "  weak: glibc %s (%s)\n", max_weak, desc_for(max_weak, weak_syms, weak_tags)
    }

    failed = 0
    if (at_most != "") {
        over_count = 0
        for (v in firm_vers) {
            if (ver_cmp(v, at_most) > 0) over[++over_count] = v
        }
        for (i = 2; i <= over_count; i++) {
            tmp = over[i]
            j = i - 1
            while (j >= 1 && ver_cmp(over[j], tmp) > 0) {
                over[j + 1] = over[j]
                j--
            }
            over[j + 1] = tmp
        }
        for (i = 1; i <= over_count; i++) {
            failed = 1
            v = over[i]
            printf "  fail: needs glibc %s (> %s): %s\n", v, at_most, desc_for(v, firm_syms, firm_tags)
        }
    }

    for (i = 1; i <= unknown_count; i++) {
        failed = 1
        u = unknown_list[i]
        usyms = sort_words(unknown_syms[u])
        if (usyms != "") {
            printf "  fail: unknown glibc need %s (%s)\n", u, usyms
        } else {
            printf "  fail: unknown glibc need %s\n", u
        }
    }

    if (unlisted_count > 0) {
        failed = 1
        printf "  fail: unlisted libraries:"
        for (i = 1; i <= unlisted_count; i++) {
            printf " %s", unlisted[i]
        }
        printf "\n"
    }

    exit failed
}
' <<<"$info"
}

at_most=""
seen_at_most=0
programs=()

while [ $# -gt 0 ]; do
  case "$1" in
    --at-most)
      [ "$seen_at_most" -eq 0 ] || die "duplicate --at-most"
      [ $# -ge 2 ] || die "missing version after --at-most"
      is_version "$2" || die "invalid version: $2"
      at_most="$2"
      seen_at_most=1
      shift 2
      ;;
    --at-most=*)
      [ "$seen_at_most" -eq 0 ] || die "duplicate --at-most"
      val="${1#--at-most=}"
      is_version "$val" || die "invalid version: $val"
      at_most="$val"
      seen_at_most=1
      shift
      ;;
    --)
      shift
      programs+=("$@")
      break
      ;;
    -*)
      die "unknown option: $1"
      ;;
    *)
      programs+=("$1")
      shift
      ;;
  esac
done

[ "${#programs[@]}" -gt 0 ] || die "usage: needs.sh [--at-most <version>] <program>..."
command -v readelf >/dev/null 2>&1 || die "readelf not found"

for prog in "${programs[@]}"; do
  [ -e "$prog" ] || die "missing file: $prog"
  [ -f "$prog" ] && [ -r "$prog" ] || die "not a readable file: $prog"
done

all_out=""
overall=0
for prog in "${programs[@]}"; do
  rc=0
  out=$(inspect_program "$prog") || rc=$?
  if [ "$rc" -eq 2 ]; then
    exit 2
  elif [ "$rc" -ne 0 ]; then
    overall=1
  fi
  all_out="${all_out:+$all_out$'\n'}$out"
done

printf '%s\n' "$all_out"
exit "$overall"
