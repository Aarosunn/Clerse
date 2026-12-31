# Which graphics chip may a program of our scripts draw on? Did one hang? See docs/DEVELOPING.md, "Graphics chips".

gpu_dir=$HOME/.cache/clerse-gpu-guard
gpu_drm=/sys/class/drm
gpu_box=() gpu_node= gpu_new= gpu_chip= gpu_watched=

gpu_refuse() { echo "GPU GUARD: $*" >&2; return 3; }

gpu_known() {
  grep -aq 'crates/vendor/gpui/src/' "$1" && grep -aqE 'blade-graphics-0\.7\.|crates/vendor/blade-graphics/src/' "$1" &&
    ! grep -aqE 'wgpu-(core|hal)|gpui_renderer_wgpu|vendor/gpui-' "$1"
}

gpu_sum() { sha256sum "$1" | cut -d' ' -f1; }
gpu_passed() { grep -qxF "$1 $2" "$gpu_dir/passed" 2>/dev/null; }
gpu_pass() { gpu_passed "$1" "$2" || { mkdir -p "$gpu_dir" && echo "$1 $2" >>"$gpu_dir/passed"; }; }

gpu_driver() { basename "$(readlink -f "$gpu_drm/$1/device/driver")"; }

gpu_log_ok() {
  local log kept
  log=$(timeout 20 journalctl -k -b --no-pager 2>/dev/null) && [[ $log == *" kernel: "* ]] ||
    { gpu_refuse "the kernel log cannot be read (journalctl -k -b), so nobody would see a hung chip. Nothing is started."; return; }
  grep -E 'i915|nvidia|NVRM|drm' <<<"$log" | grep -iE 'GPU HANG|forcewake ack|Fence expiration|wedged|Resetting chip|NVRM: Xid' >/dev/null ||
    return 0
  kept=$gpu_dir/kernel-$(</proc/sys/kernel/random/boot_id).log
  mkdir -p "$gpu_dir" && printf '%s\n' "$log" >"$kept"
  gpu_refuse "A GRAPHICS CHIP HUNG since this laptop was started. Nothing more is started until it is restarted. Kernel log: $kept"
}

gpu_guard() {
  local bin=${1:-} mode=${2:-} perf=dev/scripts/tools/perf.sh lvp name=nvidia drivers=nvidia here=--gpu-i-am-here
  gpu_box=() gpu_node= gpu_new= gpu_chip=chip gpu_watched=
  [ "$bin" = none ] || [ -r "$bin" ] || { gpu_refuse "sway_start was not told which program will draw: '$bin'"; return; }
  if [ "$mode" = --cpu ]; then
    lvp=$(compgen -G '/usr/share/vulkan/icd.d/lvp_icd*.json' | head -n 1)
    [ -n "$lvp" ] || { gpu_refuse "no lavapipe (vulkan-swrast) to draw on the CPU"; return; }
    gpu_box=(bwrap --die-with-parent --dev-bind / / --dev /dev env -u CLERSE_GPU -u WLR_RENDER_DRM_DEVICE WLR_RENDERER=pixman "VK_DRIVER_FILES=$lvp" __EGL_VENDOR_LIBRARY_FILENAMES=/dev/null
      ${CLERSE_GPU_LAYERS:+"VK_ADD_LAYER_PATH=$CLERSE_GPU_LAYERS"})
    return
  fi
  compgen -G '/dev/dri/renderD*' >/dev/null || compgen -G '/dev/nvidia[0-9]*' >/dev/null || return 0
  gpu_log_ok || return
  gpu_watched=1
  if [ "$bin" = none ] || gpu_known "$bin"; then
    gpu_node=${WLR_RENDER_DRM_DEVICE:-}
    [ -n "$gpu_node" ] || [ -n "${WLR_RENDERER:-}" ] || gpu_node=$(sway_render_node)
    return 0
  fi
  gpu_new=$(gpu_sum "$bin")
  local run="PERF_BIN_DIR=$(dirname "$(realpath "$bin")") $perf"
  gpu_passed cpu "$gpu_new" ||
    { gpu_refuse "$bin draws with new code and has not passed on the CPU. Run: $run --cpu /tmp/cpu.json"; return; }
  case $mode in --intel | --intel-i-am-here)
    gpu_passed chip "$gpu_new" ||
      { gpu_refuse "$bin has not passed on the NVIDIA chip, which goes before Intel. Run: $run --gpu-i-am-here /tmp/first.json idle"; return; }
    gpu_chip=intel name=intel drivers='i915 xe' here=--intel-i-am-here ;;
  esac
  for gpu_node in "$gpu_drm"/renderD*; do
    gpu_node=${gpu_node##*/}
    [[ " $drivers " != *" $(gpu_driver "$gpu_node") "* ]] || break
    gpu_node=
  done
  [ -n "$gpu_node" ] && gpu_node=/dev/dri/$gpu_node && [ -c "$gpu_node" ] ||
    { gpu_refuse "$bin draws with new code, which may use one chip only, and there is no render node of the $name driver."; return; }
  [ "$mode" = "$here" ] || gpu_passed "$gpu_chip" "$gpu_new" ||
    { gpu_refuse "$bin was never on the $name chip: a person at the laptop has to start it first. Run: $run $here /tmp/first.json idle"; return; }
  gpu_box=(bwrap --die-with-parent --dev-bind / / --tmpfs /dev/dri --dev-bind "$gpu_node" "$gpu_node"
    env CLERSE_GPU=$name SWAY_UNSUPPORTED_GPU=true)
}

gpu_after() {
  [ -n "$gpu_watched" ] || return "$1"
  gpu_log_ok || return
  [ "$1" != 0 ] || [ -z "$gpu_new" ] || gpu_pass "$gpu_chip" "$gpu_new"
  return "$1"
}

gpu_used() {
  local fd found
  found=$(for fd in "/proc/$1/fd/"*; do
    fd=$(readlink "$fd") || continue
    case $fd in /dev/dri/*) gpu_driver "${fd##*/}" ;; /dev/nvidia*) echo nvidia ;; esac
  done | sort -u | paste -sd+)
  echo "${found:-CPU}"
}

gpu_layer() {
  local dir json lib
  for dir in "$1" /usr/share/vulkan/explicit_layer.d; do
    json=$dir/VkLayer_khronos_validation.json
    lib=$(jq -r .layer.library_path "$json" 2>/dev/null) || continue
    case $lib in /*) ;; */*) lib=$dir/$lib ;; *) lib=/usr/lib/$lib ;; esac
    [ ! -s "$lib" ] || return 0
  done
  gpu_refuse "a pass on the CPU needs the Vulkan validation layer, and it is not in $1. Run: sudo pacman -S vulkan-validation-layers, or set VK_ADD_LAYER_PATH to a folder with its JSON"
}

gpu_checks_ok() {
  grep -q libVkLayer_khronos_validation "/proc/$2/maps" ||
    { gpu_refuse "the Vulkan validation layer was not loaded, so not everything was checked."; return; }
  grep -qE '^[0-9.]+ frame [0-9]+:' "$1" 2>/dev/null ||
    { gpu_refuse "this build does not know CLERSE_GPU_CHECKS (or drew nothing), so nothing was checked."; return; }
  ! grep -E '^[0-9.]+ (ERROR |WARN (wgpu|naga|gpui_renderer))' "$1" >&2 || gpu_refuse "the checks found the faults above."
}
