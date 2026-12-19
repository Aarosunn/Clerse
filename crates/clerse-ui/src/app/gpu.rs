//! Which Vulkan driver the window runs on: only the one of the GPU the machine shows its screen
//! with. Left alone, the Vulkan loader maps every installed driver into the process (NVIDIA's,
//! Mesa's, the software one with all of LLVM) and gpui takes the first GPU offered, the discrete
//! one: 240 MB and half a second of start-up to draw a 2D window, on the GPU that costs battery.
//!
//! `CLERSE_GPU`: `any` keeps every driver; `intel`, `amd`, `nvidia` or `nouveau` picks one. The
//! loader's own variables and the usual "use the discrete GPU" ones win over the choice here.

use std::os::unix::process::CommandExt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// The user's override of the choice.
const CHOICE: &str = "CLERSE_GPU";
/// The loader's list of driver manifests to load (globs on the file name).
const SELECT: &str = "VK_LOADER_DRIVERS_SELECT";
/// Set by someone who already chose a driver or a GPU.
const CHOSEN: [&str; 8] = [
    SELECT,
    "VK_LOADER_DRIVERS_DISABLE",
    "VK_DRIVER_FILES",
    "VK_ADD_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "ZED_DEVICE_ID",
    "DRI_PRIME",
    "__NV_PRIME_RENDER_OFFLOAD",
];

/// This process set [`SELECT`] itself.
static NARROWED: OnceLock<()> = OnceLock::new();

/// A graphics card of this machine.
#[derive(Debug, PartialEq)]
struct Card {
    /// Its kernel driver.
    driver: String,
    /// The firmware showed the boot screen on it: the screen hangs off this one.
    boot: bool,
}

/// The manifests of the Vulkan drivers for a kernel driver or a `CLERSE_GPU` name.
fn manifests(driver: &str) -> Option<&'static str> {
    Some(match driver {
        // The second one is for GPUs older than 2015.
        "i915" | "xe" | "intel" => "intel_icd*,intel_hasvk_icd*",
        "amdgpu" | "radeon" | "amd" => "radeon_icd*,amd_icd*",
        "nvidia" => "nvidia_icd*",
        "nouveau" => "nouveau_icd*",
        _ => return None,
    })
}

/// The manifests to load, or `None` for all of them.
fn choose(choice: Option<&str>, chosen: bool, cards: &[Card]) -> Option<&'static str> {
    match choice {
        Some(name) => manifests(name),
        None if chosen => None,
        None => {
            let card = match cards {
                [only] => only,
                _ => cards.iter().find(|c| c.boot)?,
            };
            manifests(&card.driver)
        }
    }
}

/// The cards under `drm` (`/sys/class/drm`).
fn cards(drm: &Path) -> Vec<Card> {
    let Ok(entries) = std::fs::read_dir(drm) else {
        return vec![];
    };
    (entries.flatten())
        .filter(|e| {
            // `card0`, not its connectors (`card0-eDP-1`).
            (e.file_name().to_str())
                .and_then(|n| n.strip_prefix("card"))
                .is_some_and(|n| n.parse::<u32>().is_ok())
        })
        .filter_map(|e| {
            let device = e.path().join("device");
            let driver = std::fs::read_link(device.join("driver")).ok()?;
            Some(Card {
                driver: driver.file_name()?.to_str()?.to_string(),
                boot: std::fs::read_to_string(device.join("boot_vga"))
                    .is_ok_and(|b| b.trim() == "1"),
            })
        })
        .collect()
}

/// Restrict the Vulkan loader to the display GPU's driver. Call first in `main`.
pub fn narrow_drivers() {
    let choice = std::env::var(CHOICE).ok();
    let chosen = CHOSEN.iter().any(|v| std::env::var_os(v).is_some());
    let cards = cards(Path::new("/sys/class/drm"));
    if let Some(select) = choose(choice.as_deref(), chosen, &cards) {
        // SAFETY: called at the top of `main`, before any other thread exists.
        unsafe { std::env::set_var(SELECT, select) };
        let _ = NARROWED.set(());
    }
}

/// Run `start`, which opens the GPU. gpui panics when no driver offers it one it can use: if the
/// choice here is to blame (the driver is not installed, the GPU is too old), start this program
/// again with every driver.
pub fn with_fallback<T>(start: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(start)).unwrap_or_else(|why| {
        if NARROWED.get().is_some()
            && let Ok(exe) = std::env::current_exe()
        {
            eprintln!("clerse: the display GPU's driver did not start; trying every driver");
            let mut again = Command::new(exe);
            again.args(std::env::args_os().skip(1)).env(CHOICE, "any");
            let e = own_environment(&mut again).exec();
            eprintln!("clerse: can't start again: {e}");
        }
        resume_unwind(why)
    })
}

/// Keep the choice out of a child process: what the user runs from Clerse picks its own GPU.
pub fn own_environment(cmd: &mut Command) -> &mut Command {
    if NARROWED.get().is_some() {
        cmd.env_remove(SELECT);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(driver: &str, boot: bool) -> Card {
        Card {
            driver: driver.into(),
            boot,
        }
    }

    #[test]
    fn the_gpu_with_the_screen_is_the_one_used() {
        let intel = manifests("i915");
        let laptop = [card("nvidia", false), card("i915", true)];
        assert_eq!(choose(None, false, &laptop), intel);
        let desktop = [card("nvidia", true), card("amdgpu", false)];
        assert_eq!(choose(None, false, &desktop), Some("nvidia_icd*"));
        // One card needs no boot flag (it is absent off PCI).
        assert_eq!(choose(None, false, &[card("xe", false)]), intel);
    }

    #[test]
    fn no_clear_answer_leaves_every_driver() {
        assert_eq!(choose(None, false, &[]), None);
        let unclear = [card("nvidia", false), card("i915", false)];
        assert_eq!(choose(None, false, &unclear), None);
        assert_eq!(choose(None, false, &[card("virtio-pci", true)]), None);
    }

    #[test]
    fn the_users_choice_wins() {
        let laptop = [card("nvidia", false), card("i915", true)];
        assert_eq!(choose(Some("any"), false, &laptop), None);
        assert_eq!(choose(Some("nvidia"), false, &laptop), Some("nvidia_icd*"));
        assert_eq!(
            choose(None, true, &laptop),
            None,
            "VK_DRIVER_FILES and such"
        );
    }

    #[test]
    fn cards_are_read_without_their_connectors() {
        let dir = tempfile::tempdir().unwrap();
        for (name, driver, boot) in [("card0", "nvidia", "0\n"), ("card1", "i915", "1\n")] {
            let device = dir.path().join(name).join("device");
            std::fs::create_dir_all(&device).unwrap();
            let target = Path::new("../../bus/pci/drivers").join(driver);
            std::os::unix::fs::symlink(target, device.join("driver")).unwrap();
            std::fs::write(device.join("boot_vga"), boot).unwrap();
        }
        std::fs::create_dir_all(dir.path().join("card1-eDP-1/device")).unwrap();
        let mut found = cards(dir.path());
        found.sort_by(|a, b| a.driver.cmp(&b.driver));
        assert_eq!(found, [card("i915", true), card("nvidia", false)]);
    }
}
