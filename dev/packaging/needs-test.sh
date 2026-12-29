#!/usr/bin/env bash
set -euo pipefail

script_dir=$(cd "$(dirname "$0")" && pwd)
needs="$script_dir/needs.sh"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/bin" "$tmp/fixtures" "$tmp/progs"

printf '#!/usr/bin/env bash\nset -euo pipefail\ntarget=""\nfor arg in "$@"; do\n  case "$arg" in\n    -*) ;;\n    *) target="$arg" ;;\n  esac\ndone\ncase "$(basename "$target")" in\n  non_elf)\n    printf "readelf: Error: Not an ELF file\\n" >&2\n    exit 1\n    ;;\n  *)\n    cat "%s/$(basename "$target").txt"\n    ;;\nesac\n' "$tmp/fixtures" >"$tmp/bin/readelf"
chmod +x "$tmp/bin/readelf"

export PATH="$tmp/bin:$PATH"

make_prog() {
  local name="$1"
  : >"$tmp/progs/$name"
  cat >"$tmp/fixtures/$name.txt"
}

make_prog prog_243 <<'EOF'
ELF Header:
  Type:                              DYN (Position-Independent Executable file)

Dynamic section at offset 0x1000 contains 7 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libxcb.so.1]
 0x0000000000000001 (NEEDED)             Shared library: [libxkbcommon.so.0]
 0x0000000000000001 (NEEDED)             Shared library: [libxkbcommon-x11.so.0]
 0x0000000000000001 (NEEDED)             Shared library: [libgcc_s.so.1]
 0x0000000000000001 (NEEDED)             Shared library: [libm.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [ld-linux-x86-64.so.2]

Symbol table '.dynsym' contains 8 entries:
   Num:    Value          Size Type    Bind   Vis      Ndx Name
     1: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND __libc_start_main@GLIBC_2.34 (2)
     2: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND acosf@GLIBC_2.43 (3)
     3: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND asinf@GLIBC_2.43 (3)
     4: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND coshf@GLIBC_2.43 (3)
     5: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND sinhf@GLIBC_2.43 (3)
     6: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND acoshf@GLIBC_2.43 (3)
     7: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND atan2f@GLIBC_2.43 (3)

Version needs section '.gnu.version_r' contains 2 entries:
  000000: Version: 1  File: libc.so.6  Cnt: 1
  0x0020:   Name: GLIBC_2.34  Flags: none  Version: 2
  0x0010: Version: 1  File: libm.so.6  Cnt: 1
  0x0030:   Name: GLIBC_2.43  Flags: none  Version: 3
EOF

make_prog prog_234_weak239 <<'EOF'
ELF Header:
  Type:                              DYN (Position-Independent Executable file)

Dynamic section at offset 0x1000 contains 4 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libgcc_s.so.1]
 0x0000000000000001 (NEEDED)             Shared library: [libm.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [ld-linux-x86-64.so.2]

Symbol table '.dynsym' contains 5 entries:
   Num:    Value          Size Type    Bind   Vis      Ndx Name
     1: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND __libc_start_main@GLIBC_2.34 (2)
     2: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND dlopen@GLIBC_2.34 (2)
     3: 0000000000000000     0 FUNC    WEAK   DEFAULT  UND pidfd_spawnp@GLIBC_2.39 (3)
     4: 0000000000000000     0 FUNC    WEAK   DEFAULT  UND pidfd_getpid@GLIBC_2.39 (3)

Version needs section '.gnu.version_r' contains 1 entries:
  000000: Version: 1  File: libc.so.6  Cnt: 2
  0x0010:   Name: GLIBC_2.34  Flags: none  Version: 2
  0x0020:   Name: GLIBC_2.39  Flags: WEAK  Version: 3
EOF

make_prog prog_24 <<'EOF'
ELF Header:
  Type:                              EXEC (Executable file)

Dynamic section at offset 0x1000 contains 1 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]

Symbol table '.dynsym' contains 2 entries:
   Num:    Value          Size Type    Bind   Vis      Ndx Name
     1: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND __stack_chk_fail@GLIBC_2.4 (2)

Version needs section '.gnu.version_r' contains 1 entries:
  000000: Version: 1  File: libc.so.6  Cnt: 1
  0x0010:   Name: GLIBC_2.4  Flags: none  Version: 2
EOF

make_prog prog_abi_relr <<'EOF'
ELF Header:
  Type:                              DYN (Position-Independent Executable file)

Dynamic section at offset 0x1000 contains 1 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]

Symbol table '.dynsym' contains 2 entries:
   Num:    Value          Size Type    Bind   Vis      Ndx Name
     1: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND __libc_start_main@GLIBC_2.34 (2)

Version needs section '.gnu.version_r' contains 1 entries:
  000000: Version: 1  File: libc.so.6  Cnt: 2
  0x0010:   Name: GLIBC_2.34  Flags: none  Version: 2
  0x0020:   Name: GLIBC_ABI_DT_RELR  Flags: none  Version: 3
EOF

make_prog prog_abi_x <<'EOF'
ELF Header:
  Type:                              DYN (Position-Independent Executable file)

Dynamic section at offset 0x1000 contains 1 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]

Symbol table '.dynsym' contains 2 entries:
   Num:    Value          Size Type    Bind   Vis      Ndx Name
     1: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND __libc_start_main@GLIBC_2.34 (2)

Version needs section '.gnu.version_r' contains 1 entries:
  000000: Version: 1  File: libc.so.6  Cnt: 2
  0x0010:   Name: GLIBC_2.34  Flags: none  Version: 2
  0x0020:   Name: GLIBC_ABI_X  Flags: none  Version: 3
EOF

make_prog prog_bad_lib <<'EOF'
ELF Header:
  Type:                              DYN (Position-Independent Executable file)

Dynamic section at offset 0x1000 contains 2 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [libwayland-client.so.0]

Symbol table '.dynsym' contains 2 entries:
   Num:    Value          Size Type    Bind   Vis      Ndx Name
     1: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND __libc_start_main@GLIBC_2.34 (2)

Version needs section '.gnu.version_r' contains 1 entries:
  000000: Version: 1  File: libc.so.6  Cnt: 1
  0x0010:   Name: GLIBC_2.34  Flags: none  Version: 2
EOF

make_prog rel_obj <<'EOF'
ELF Header:
  Type:                              REL (Relocatable file)
EOF

: >"$tmp/progs/non_elf"

make_prog prog_readelf_error <<'EOF'
ELF Header:
  Type:                              DYN (Position-Independent Executable file)
readelf: Error: Reading 2176 bytes extends past end of file for section headers
readelf: Error: the dynamic segment offset + size exceeds the size of the file

There is no dynamic section in this file.
EOF

make_prog prog_missing_glibc <<'EOF'
ELF Header:
  Type:                              DYN (Position-Independent Executable file)

Dynamic section at offset 0x1000 contains 1 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]

No version information found in this file.
EOF

abi_fixture=$(<"$tmp/fixtures/prog_abi_x.txt")
make_prog prog_abi_gnu2_tls <<<"${abi_fixture/GLIBC_ABI_X/GLIBC_ABI_GNU2_TLS}"
make_prog prog_abi_x86_64_plt <<<"${abi_fixture/GLIBC_ABI_X/GLIBC_ABI_DT_X86_64_PLT}"

out=""

run_case() {
  local name="$1"
  local want_rc="$2"
  shift 2
  local rc=0
  out=$("$needs" "$@" 2>&1) || rc=$?
  if [ "$rc" -ne "$want_rc" ]; then
    printf 'FAIL [%s]: expected exit %s, got %s\noutput:\n%s\n' "$name" "$want_rc" "$rc" "$out" >&2
    exit 1
  fi
}

assert_has() {
  local name="$1"
  local needle="$2"
  if ! grep -Fqw -- "$needle" <<<"$out"; then
    printf 'FAIL [%s]: missing %s in output:\n%s\n' "$name" "$needle" "$out" >&2
    exit 1
  fi
}

assert_one_line() {
  local name="$1"
  local lines
  lines=$(printf '%s\n' "$out" | wc -l)
  if [ -z "$out" ] || [ "$lines" -ne 1 ]; then
    printf 'FAIL [%s]: expected 1 line, got %s:\n%s\n' "$name" "$lines" "$out" >&2
    exit 1
  fi
}

run_case "2.43 report without limit" 0 "$tmp/progs/prog_243"
assert_has "2.43 report" "2.43"
for fn in acosf asinf coshf sinhf acoshf atan2f; do
  assert_has "2.43 report fn $fn" "$fn"
done

run_case "2.43 passes at 2.43" 0 --at-most 2.43 "$tmp/progs/prog_243"
assert_has "2.43 equal" "2.43"

run_case "2.43 refused at 2.35" 1 --at-most 2.35 "$tmp/progs/prog_243"
assert_has "2.43 refused" "2.43"
for fn in acosf asinf coshf sinhf acoshf atan2f; do
  assert_has "2.43 refused fn $fn" "$fn"
done

run_case "2.34 with weak 2.39 passes without limit" 0 "$tmp/progs/prog_234_weak239"
assert_has "2.34 no limit" "2.34"
assert_has "weak 2.39 no limit" "2.39"

run_case "2.34 with weak 2.39 passes at 2.35" 0 --at-most 2.35 "$tmp/progs/prog_234_weak239"
assert_has "2.34 present" "2.34"
assert_has "2.34 fn" "__libc_start_main"
assert_has "weak 2.39 printed" "2.39"
assert_has "weak 2.39 fn" "pidfd_spawnp"

run_case "2.4 passes at 2.35" 0 --at-most 2.35 "$tmp/progs/prog_24"
assert_has "2.4 present" "2.4"
assert_has "2.4 fn" "__stack_chk_fail"

run_case "GLIBC_ABI_DT_RELR refused at 2.35" 1 --at-most 2.35 "$tmp/progs/prog_abi_relr"
assert_has "GLIBC_ABI_DT_RELR version" "2.36"
assert_has "GLIBC_ABI_DT_RELR name" "GLIBC_ABI_DT_RELR"

run_case "GLIBC_ABI_DT_RELR passes at 2.36" 0 --at-most 2.36 "$tmp/progs/prog_abi_relr"
assert_has "GLIBC_ABI_DT_RELR 2.36" "2.36"

run_case "unknown GLIBC_ABI_X fails" 1 "$tmp/progs/prog_abi_x"
assert_has "unknown GLIBC_ABI_X named" "GLIBC_ABI_X"

run_case "unlisted library fails" 1 --at-most 2.35 "$tmp/progs/prog_bad_lib"
assert_has "unlisted lib named" "libwayland-client.so.0"

run_case "multiple programs fail if one fails" 1 --at-most 2.35 "$tmp/progs/prog_234_weak239" "$tmp/progs/prog_243"
assert_has "multi prog 1" "prog_234_weak239"
assert_has "multi prog 2" "prog_243"

run_case "valid then non-elf exits 2 with one line" 2 --at-most 2.35 "$tmp/progs/prog_24" "$tmp/progs/non_elf"
assert_one_line "valid then non-elf"

run_case "missing file" 2 "$tmp/progs/does_not_exist"
assert_one_line "missing file"

run_case "non-elf file" 2 "$tmp/progs/non_elf"
assert_one_line "non-elf file"

run_case "relocatable object" 2 "$tmp/progs/rel_obj"
assert_one_line "relocatable object"

run_case "no args" 2
assert_one_line "no args"

run_case "missing version arg" 2 --at-most
assert_one_line "missing version arg"

run_case "bad version arg" 2 --at-most abc "$tmp/progs/prog_24"
assert_one_line "bad version arg"

run_case "unknown flag" 2 --bogus "$tmp/progs/prog_24"
assert_one_line "unknown flag"

run_case "no program after option" 2 --at-most 2.35
assert_one_line "no program after option"

assert_output() {
  local name="$1" expected="$2"
  if [[ $out != "$expected" ]]; then
    printf 'FAIL [%s]: expected output:\n%s\ngot:\n%s\n' "$name" "$expected" "$out" >&2
    exit 1
  fi
}

readelf_error_with_success_status() {
  local prog="$tmp/progs/prog_readelf_error"
  run_case "${FUNCNAME[0]}" 2 --at-most 2.35 "$tmp/progs/prog_24" "$prog"
  assert_output "${FUNCNAME[0]}" "cannot be read whole: $prog"
}

libc_without_glibc_needs() {
  local prog="$tmp/progs/prog_missing_glibc"
  run_case "${FUNCNAME[0]}" 2 "$prog"
  assert_output "${FUNCNAME[0]}" "cannot be read whole: $prog"
}

unknown_glibc_abi_gnu2_tls() {
  local prog="$tmp/progs/prog_abi_gnu2_tls"
  run_case "${FUNCNAME[0]}" 1 "$prog"
  assert_output "${FUNCNAME[0]}" "$prog: glibc 2.34 (__libc_start_main)
  fail: unknown glibc need GLIBC_ABI_GNU2_TLS"
}

unknown_glibc_abi_dt_x86_64_plt() {
  local prog="$tmp/progs/prog_abi_x86_64_plt"
  run_case "${FUNCNAME[0]}" 1 "$prog"
  assert_output "${FUNCNAME[0]}" "$prog: glibc 2.34 (__libc_start_main)
  fail: unknown glibc need GLIBC_ABI_DT_X86_64_PLT"
}

usage_names_the_exit_codes() {
  run_case "${FUNCNAME[0]}" 2
  assert_output "${FUNCNAME[0]}" "usage: needs.sh [--at-most <version>] <program>... (the glibc and libraries each needs; exit 0 fine, 1 refused, 2 wrong call or unreadable file)"
}

failed=0
for test in readelf_error_with_success_status libc_without_glibc_needs \
            unknown_glibc_abi_gnu2_tls unknown_glibc_abi_dt_x86_64_plt \
            usage_names_the_exit_codes; do
  ( "$test" ) || failed=1
done
(( failed == 0 )) || exit 1

printf 'needs-test.sh: all cases passed\n'
