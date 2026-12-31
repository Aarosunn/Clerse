#!/usr/bin/env bash
set -uo pipefail
usage() {
  cat >&2 <<'EOF'
The scripts of .github/workflows/night.yml: the built Clerse is tried (system.sh) on four other Linux systems, each in a container.

  dev/scripts/test/night.sh --systems                  the systems that $MESSAGE, a commit message, asks for, as JSON
  dev/scripts/test/night.sh --packages <os-release>    the packages that system.sh needs on that system
  dev/scripts/test/night.sh <out-dir>                  inside the container, as root: installs them, then runs system.sh as a user

The first line of the message is "night" (all four), "night <system> ..." or "stop" (none). The systems:
ubuntu-22.04 debian-12 opensuse-leap-16.1 fedora-45. Without GitHub:

  docker run --rm --init -v "$PWD:/clerse:ro" -v <out-dir>:/out debian:12 /clerse/dev/scripts/test/night.sh /out

--init, or ended daemons stay behind and "clean" fails. The programs in .target have to suit the oldest glibc (needs.sh).
A display with a failed step is tried once more, and the second try counts for it. When the packages cannot be fetched every
step is untried; so is an empty X11 picture on Ubuntu 22.04 and Debian 12, whose Mesa is too old for it. The LINUX lines come
out as GitHub notices, one for each display, and stand in <out-dir>/result.txt; pictures and logs are in try-1 and try-2.
Exits 1 when a step failed or none was tried, 2 when called wrongly, else 0.
EOF
  exit 2
}
root=$(cd "$(dirname "$0")/../../.." && pwd)
systems=(ubuntu-22.04 debian-12 opensuse-leap-16.1 fedora-45)
declare -A images=([ubuntu-22.04]=ubuntu:22.04 [debian-12]=debian:12 [opensuse-leap-16.1]=opensuse/leap:16.1 [fedora-45]=fedora:45)

refuse() { echo "::error title=night::$*" >&2; exit 2; }

asked_systems() {
  local words word system list=
  read -ra words <<<"${MESSAGE%%$'\n'*}"
  case ${words[0]:-} in
    stop) [ ${#words[@]} = 1 ] || refuse "stop stands alone"; echo '[]'; return ;;
    night) ;;
    *) refuse "the commit message begins with neither night nor stop" ;;
  esac
  for word in "${words[@]:1}"; do
    [[ " ${systems[*]} " == *" $word "* ]] || refuse "no system is called ${word//[^A-Za-z0-9._-]/?}, only: ${systems[*]}"
  done
  for system in "${systems[@]}"; do
    [ ${#words[@]} = 1 ] || [[ " ${words[*]:1} " == *" $system "* ]] || continue
    list+=${list:+,}{\"system\":\"$system\",\"image\":\"${images[$system]}\"}
  done
  echo "[$list]"
}

system_of() { (. "$(realpath "$1")" && echo "$ID-${VERSION_ID:-}"); }

packages() {
  case $1 in
    ubuntu-22.04 | debian-12)
      echo jq python3 socat procps gawk util-linux sway grim xvfb libxtst6 mesa-vulkan-drivers \
        libvulkan1 libwayland-client0 libxcb1 libxkbcommon0 libxkbcommon-x11-0 libgcc-s1 ;;
    opensuse-leap-16.1)
      echo jq python3 socat procps gawk util-linux sway grim xorg-x11-server-Xvfb libXtst6 libvulkan_lvp \
        libvulkan1 libwayland-client0 libxcb1 libxkbcommon0 libxkbcommon-x11-0 libgcc_s1 ;;
    fedora-45)
      echo jq python3 socat procps-ng gawk util-linux sway grim xorg-x11-server-Xvfb libXtst mesa-vulkan-drivers \
        vulkan-loader libwayland-client libxcb libxkbcommon libxkbcommon-x11 libgcc ;;
    *) refuse "the packages for $1 are not known, only those for: ${systems[*]}" ;;
  esac
}

fetch() {
  case $1 in
    ubuntu-* | debian-*)
      export DEBIAN_FRONTEND=noninteractive
      apt-get -qq -o Acquire::Retries=3 -o APT::Update::Error-Mode=any update &&
        apt-get -qq -o Acquire::Retries=3 -y --no-install-recommends install "${@:2}" ;;
    opensuse-*) zypper -nq --gpg-auto-import-keys refresh && zypper -nq install --no-recommends "${@:2}" ;;
    fedora-*) dnf -yq --setopt=install_weak_deps=False install "${@:2}" ;;
  esac
}
install_packages() {
  local n names
  read -ra names <<<"$2"
  export -f fetch
  for n in 1 2; do
    timeout -k 10 240 bash -c 'fetch "$@"' fetch "$1" "${names[@]}" >"$out/install-$n.log" 2>&1 && return
    echo "the packages could not be fetched: $(tr '\r' '\n' <"$out/install-$n.log" | grep -v '^[[:space:]]*$' | tail -n 1)"
  done
  return 1
}

as_user() { setpriv --reuid 1000 --regid 1000 --clear-groups env HOME=/tmp/night-home "$@"; }
mesa_too_old() {
  case $1 in
    ubuntu-22.04 | debian-12)
      awk '$3 == "x11" && $4 == "picture" && $5 == "fail" && /the picture is as good as empty$/ {
        $0 = $1 " " $2 " x11 picture untried the software driver of this Mesa cannot draw in a window of depth 32, as ours is"
      } { print; fflush() }' ;;
    *) cat ;;
  esac
}
try() {
  install -d -o 1000 -g 1000 /tmp/night-home "$out/$2"
  as_user "$root/dev/scripts/test/system.sh" "$out/$2" | mesa_too_old "$1" | tee "$out/$2.txt"
}
of_display() { awk -v display="$1" '$1 == "LINUX" && $3 == display { found = 1; print } END { exit !found }' "$2" 2>/dev/null; }
failures() { awk '$1 == "LINUX" && $5 == "fail" { found = 1; print } END { exit !found }' "$@"; }

result_of() {
  if of_display "$1" "$out/try-1.txt" | failures >/dev/null && of_display "$1" "$out/try-2.txt"; then return; fi
  of_display "$1" "$out/try-1.txt"
}

notice() {
  local text
  text=$(sed 's/%/%25/g; s/\r//g' | awk '{ printf "%s%s", (NR > 1 ? "%0A" : ""), $0 }')
  [ -z "$text" ] || echo "::notice title=$1::$text"
}

try_system() {
  local system names why display
  system=$(system_of /etc/os-release)
  names=$(packages "$system") || exit
  mkdir -p "$out" && rm -rf "${out:?}"/{try-1,try-2,try-1.txt,try-2.txt,result.txt} || exit 2
  if why=$(install_packages "$system" "$names"); then
    [[ $system != fedora-* ]] || setcap -r "$(realpath /usr/bin/sway)"
    mkdir -p /tmp/.X11-unix && chmod 1777 /tmp/.X11-unix
    try "$system" try-1
    if failures "$out/try-1.txt" >/dev/null; then
      echo "a step failed: once more"
      try "$system" try-2
    fi
  else
    "$root/dev/scripts/test/system.sh" "$out/try-1" 2>&1 |
      why=${why##*$'\n'} awk '$1 == "LINUX" { print $1, $2, $3, $4, "untried", substr(ENVIRON["why"], 1, 300) }' >"$out/try-1.txt"
  fi
  for display in - wayland x11; do
    result_of "$display" >"$out/result-part.txt"
    notice "$system $display" <"$out/result-part.txt"
    cat "$out/result-part.txt" >>"$out/result.txt"
  done
  rm "$out/result-part.txt"
  [ ! -e "$out/try-2.txt" ] || failures "$out/try-1.txt" | notice "$system first try"
  chmod -R a+rX "$out"
  [ -s "$out/result.txt" ] || { echo "::error title=night::system.sh said nothing"; exit 1; }
  ! failures "$out/result.txt" >/dev/null
}

case ${1:-} in
  --systems) [ $# = 1 ] && [ -n "${MESSAGE+set}" ] || usage; asked_systems ;;
  --packages) [ $# = 2 ] && [ -r "$2" ] || usage; packages "$(system_of "$2")" ;;
  '' | -*) usage ;;
  *) [ $# = 1 ] && [ "$(id -u)" = 0 ] || usage; out=$(realpath -m "$1"); try_system ;;
esac
