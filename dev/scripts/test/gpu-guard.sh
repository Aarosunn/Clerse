#!/usr/bin/env bash
# lib/gpu-guard.sh, given each fault it is there for, has to refuse; the known build has to pass. A few seconds, no arguments, in
# a sandbox where each graphics chip is /dev/null, the kernel log a file, and sway and the programs stand-ins.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
if [ -z "${GUARD_BOX:-}" ]; then
  box=$(mktemp -d)
  trap 'rm -rf "$box"' EXIT
  mkdir -p "$box"/{bin,home,run,layers,known,new,plain,ours,ours-new}
  echo '{"layer": {"library_path": "./layer.so"}}' >"$box/layers/VkLayer_khronos_validation.json"
  echo x >"$box/layers/layer.so"
  GUARD_BOX=$box HOME=$box/home XDG_RUNTIME_DIR=$box/run PATH=$box/bin:$PATH bwrap --die-with-parent --dev-bind / / --dev /dev \
    --dev-bind /dev/null /dev/dri/renderD128 --dev-bind /dev/null /dev/dri/renderD129 --tmpfs /sys/class/drm \
    --tmpfs /usr/share/vulkan --ro-bind "$box/layers" /usr/share/vulkan/explicit_layer.d "$(realpath "$0")"
  exit
fi

box=$GUARD_BOX failed=0
export VK_ADD_LAYER_PATH=$box/own
unset WLR_RENDER_DRM_DEVICE WLR_RENDERER CLERSE_GPU PERF_RUNS PERF_BUILD
card() {
  mkdir -p "/sys/class/drm/$1/device" "$box/drivers/$2"
  ln -sfn "$box/drivers/$2" "/sys/class/drm/$1/device/driver"
  echo "$3" >"/sys/class/drm/$1/device/boot_vga"
}
card renderD128 i915 1
card renderD129 nvidia 0
program() {
  printf '#!/bin/sh\n# %s\n' "$2" >"$box/$1/clerse"
  printf '#!/bin/sh\n' | tee "$box/$1/clerse-daemon" >"$box/$1/clerse-fake-claude"
  chmod +x "$box/$1"/*
}
program known 'crates/vendor/gpui/src/window.rs blade-graphics-0.7.1'
program new 'crates/vendor/gpui-0.3/gpui/src/window.rs wgpu-core-31.0.1'
says() { printf 'Dec 25 04:14:44 host kernel: %s\n' "$1" >>"$box/kernel"; }
quiet() { rm -f "$box/kernel" "$box/unreadable" "$box/hangs-in"; says 'i915 0000:00:02.0: [drm] GT0: GuC firmware loaded'; }

stand_in() { { echo '#!/bin/sh'; cat; } >"$box/bin/$1"; chmod +x "$box/bin/$1"; }
stand_in journalctl <<'SH'
[ ! -e "$GUARD_BOX/unreadable" ] || { echo '-- No entries --'; exit "$(cat "$GUARD_BOX/unreadable")"; }
cat "$GUARD_BOX/kernel"
SH
stand_in sway <<'SH'
{ ls /dev/dri 2>/dev/null; echo "${WLR_RENDER_DRM_DEVICE:-}"; echo "${CLERSE_GPU:-}"; } | paste -sd' ' >"$GUARD_BOX/drew"
exec python3 -c 'import os, socket, time; s = socket.socket(socket.AF_UNIX); s.bind(os.environ["SWAYSOCK"]); time.sleep(60)'
SH
stand_in one-run <<'SH'
echo "$5 $8" >>"$GUARD_BOX/runs"
[ "$(wc -l <"$GUARD_BOX/runs")" != "$(cat "$GUARD_BOX/hangs-in" 2>/dev/null)" ] ||
  { echo 'Dec 25 04:14:44 host kernel: i915 0000:00:02.0: [drm] GPU HANG: ecode 12' >>"$GUARD_BOX/kernel"; exit 1; }
jq -n '{ui_rss_kb: {end: 1, peak: 1}, daemon_rss_kb: null, frame_ms: {p50: 1, p95: 1, max: 1, count: 1}, gpu: "stand-in"}' >"$7"
SH

is() { if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: $2, not $3"; failed=1; fi; }
source "$root/dev/scripts/lib/sway.sh"
run() {
  rm -f "$box/drew"
  ( sway_start "$box" 100 100 1 test "$box/$1/clerse" "${2:-}" 2>"$box/said" && { [ -z "${midway:-}" ] || says "$midway"; }; sway_stop $? 2>>"$box/said" )
  echo "$?:$(cat "$box/drew" 2>/dev/null)"
}
said() { grep -c "$1" "$box/said"; }
perf() { rm -f "$box/runs"; PERF_CAP_RUN=$box/bin/one-run PERF_BIN_DIR=$box/$1 "$root/dev/scripts/tools/perf.sh" "${@:2}" "$box/out.json" ${only:-} >"$box/said" 2>&1; echo $?; }
runs() { wc -l <"$box/runs" 2>/dev/null || echo 0; }

quiet
is "the known build: both chips in reach, as before, on the one of the desktop" "$(run known)" "0:renderD128 renderD129 /dev/dri/renderD128 "
program ours 'crates/vendor/gpui/src/window.rs crates/vendor/blade-graphics/src/vulkan/init.rs'
is "the known build with our copy of blade" "$(run ours)" "0:renderD128 renderD129 /dev/dri/renderD128 "
program ours-new 'crates/vendor/gpui/src/window.rs crates/vendor/blade-graphics/src/vulkan/init.rs wgpu-core-31.0.1'
is "our copy of blade beside wgpu is a new build" "$(run ours-new)" 3:

is "a program that was not named" "$(sway_start "$box" 100 100 1 test 2>/dev/null; echo $?)" 3

is "a new build" "$(run new)" 3:
is "a new build: the command to run" "$(said "PERF_BIN_DIR=$box/new dev/scripts/tools/perf.sh --cpu ")" 1
is "a new build: --gpu-i-am-here does not replace the CPU" "$(run new --gpu-i-am-here)" 3:
program plain 'nothing known in here'
is "an unknown build is a new one" "$(run plain)" 3:

is "on the CPU: no lavapipe" "$(run new --cpu) $(said lavapipe)" "3: 1"
mkdir -p /usr/share/vulkan/icd.d && touch /usr/share/vulkan/icd.d/lvp_icd.json
is "on the CPU: no chip in reach" "$(run new --cpu)" "0: "

is "perf --cpu: some scenarios" "$(only=idle perf new --cpu) $(run new)" "0 3:"
echo 7 >"$box/hangs-in"
is "perf --cpu: a run that fails" "$(perf new --cpu) $(quiet; run new) $(said 'has not passed on the CPU')" "1 3: 1"
quiet
is "perf --cpu: all" "$(perf new --cpu) $(cut -d' ' -f2 "$box/runs" | sort | uniq -c | xargs)" "0 6 --cpu 6 --cpu-checked"

cp /usr/bin/sleep "$box/libVkLayer_khronos_validation"
"$box/libVkLayer_khronos_validation" 60 >/dev/null 2>&1 & loaded=$!
sleep 0.2
checks() { printf '0.0100 %s\n' "$@" >"$box/checks"; gpu_checks_ok "$box/checks" "${layer_pid:-$loaded}" 2>/dev/null; echo $?; }
is "checks: a frame, and a warning that is not about drawing" "$(checks 'frame 1: 3 quads' 'WARN zbus: no bus')" 0
is "checks: no frame" "$(checks 'WARN zbus: no bus')" 3
is "checks: an error" "$(checks 'frame 1: 3 quads' 'ERROR wgpu_hal::vulkan::instance: VALIDATION')" 3
is "checks: a warning about drawing" "$(checks 'frame 1: 3 quads' 'WARN wgpu_hal::vulkan::instance: VALIDATION')" 3
is "checks: no file" "$(gpu_checks_ok "$box/none" "$loaded" 2>/dev/null; echo $?)" 3
is "checks: the layer was not loaded" "$(layer_pid=$$ checks 'frame 1: 3 quads')" 3
kill "$loaded"
layer() { mkdir -p "$box/own" && echo "{\"layer\": {\"library_path\": \"$1\"}}" >"$box/own/VkLayer_khronos_validation.json"; }
layer ../layers/layer.so
mv "$box/layers/VkLayer_khronos_validation.json" "$box/layers/away"
is "layer: a copy of our own" "$(gpu_layer "$box/own" 2>/dev/null; echo $?)" 0
layer ../layers/gone.so
is "layer: its library is missing" "$(gpu_layer "$box/own" 2>/dev/null; echo $?) $(perf new --cpu)" "3 3"
is "layer: none" "$(gpu_layer "$box/none" 2>/dev/null; echo $?)" 3
mv "$box/layers/away" "$box/layers/VkLayer_khronos_validation.json"

is "never on a chip: refused without a person" "$(run new) $(said gpu-i-am-here)" "3: 1"
rm -r /sys/class/drm/renderD129
is "no NVIDIA chip" "$(run new --gpu-i-am-here) $(said 'no render node of the nvidia')" "3: 1"
card renderD129 nouveau 0
is "no NVIDIA driver" "$(run new --gpu-i-am-here)" 3:
card renderD129 nvidia 0
midway='NVRM: Xid (PCI:0000:01:00): 109, pid=1, name=clerse'
is "a first run that hangs the chip" "$(run new --gpu-i-am-here)" "3:renderD129 /dev/dri/renderD129 nvidia"
midway=
quiet
is "... is not one that passed" "$(run new)" 3:
is "Intel before NVIDIA: refused, with a person too" "$(run new --intel-i-am-here) $(said 'has not passed on the NVIDIA chip')" "3: 1"
is "the first run: only the NVIDIA chip in reach" "$(run new --gpu-i-am-here)" "0:renderD129 /dev/dri/renderD129 nvidia"
is "after it: without a person" "$(run new)" "0:renderD129 /dev/dri/renderD129 nvidia"
is "Intel: refused without a person" "$(run new --intel) $(said intel-i-am-here)" "3: 1"
midway='i915 0000:00:02.0: [drm] GPU HANG: ecode 12'
is "Intel: a first run that hangs the chip" "$(run new --intel-i-am-here)" "3:renderD128 /dev/dri/renderD128 intel"
midway=
quiet
is "... is not one that passed" "$(run new --intel)" 3:
is "Intel, the first run: only that chip in reach" "$(run new --intel-i-am-here)" "0:renderD128 /dev/dri/renderD128 intel"
is "Intel, after it: without a person" "$(run new --intel)" "0:renderD128 /dev/dri/renderD128 intel"
is "... and only when it is asked for" "$(run new)" "0:renderD129 /dev/dri/renderD129 nvidia"
is "perf --intel: the mode reaches each run" "$(only=idle perf new --intel) $(sort "$box/runs" | uniq -c | xargs)" "0 3 idle --intel"
card renderD129 i915 1; card renderD128 nvidia 0
is "the NVIDIA chip by its driver, not its number" "$(run new)" "0:renderD128 /dev/dri/renderD128 nvidia"
card renderD128 i915 1; card renderD129 nvidia 0
echo '# one byte more' >>"$box/new/clerse"
is "a binary changed after its pass" "$(run new)" 3:
is "... on Intel" "$(run new --intel-i-am-here)" 3:

for text in 'i915 0000:00:02.0: [drm] GPU HANG: ecode 12:1:85dffffb, in clerse [671539]' \
  'i915 0000:00:02.0: [drm] *ERROR* render: timed out waiting for forcewake ack request.' \
  'Fence expiration time out i915-0000:00:02.0:clerse[671539]:2f6!' 'i915 0000:00:02.0: [drm] *ERROR* GT0: Failed to reset; wedged' \
  'i915 0000:00:02.0: [drm] Resetting chip for stopped heartbeat on rcs0' 'NVRM: Xid (PCI:0000:01:00): 109, pid=1, name=clerse'; do
  quiet
  midway=$text
  is "during a run: ${text:0:60}" "$(run known | cut -d: -f1) $(said 'A GRAPHICS CHIP HUNG')" "3 1"
  midway=
  is "... and nothing starts after it" "$(run known)" 3:
done
is "the kernel log is kept" "$(grep -c Xid "$HOME"/.cache/clerse-gpu-guard/kernel-*.log)" 1
quiet
says '[UFW BLOCK] IN=wlan0 the wedged door'
is "a message of something else" "$(run known | cut -d: -f1)" 0
for status in 0 1; do
  echo "$status" >"$box/unreadable"
  is "a log that cannot be read (journalctl says $status)" "$(run known)" 3:
done
quiet

is "perf with the known build: six scenarios, three times" "$(perf known) $(runs)" "0 18"
is "perf: the result names the chip" "$(jq -r '[.scenarios[].gpu] | unique | join(" ")' "$box/out.json")" stand-in
echo 4 >"$box/hangs-in"
is "perf: a chip that hangs in the fourth run, which fails: no fifth" "$(perf known) $(runs)" "3 4"
exit "$failed"
