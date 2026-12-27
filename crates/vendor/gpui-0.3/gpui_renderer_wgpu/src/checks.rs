//! Clerse: what wgpu warns of goes to stderr. `CLERSE_GPU_CHECKS=<file>` draws with every check there is and writes what they say, and each
//! frame, to the file: the Vulkan validation layer (if installed), WGSL compiled and checked by wgpu
//! in place of the shaders of `build.rs`, and the ranges that the shaders read. `CLERSE_GPU_MEMORY=<file>` writes what the
//! allocator holds of the driver, for `dev/scripts/tools/gpu-mem.sh`.

use gpui::{PathCurve, PathPaint, PathTile, Scene};
use log::{LevelFilter, Log, Metadata, Record};
use parking_lot::Mutex;
use std::{env, fs::File, io::Write as _, ops::Range, sync::OnceLock, time::Instant};

struct Checks {
    file: Mutex<File>,
    start: Instant,
}

struct Messages;

impl Checks {
    /// Into the file that the variable names, if it is set.
    fn into_file_of(variable: &str) -> Option<Self> {
        let path = env::var_os(variable)?;
        let file = File::create(&path)
            .unwrap_or_else(|e| panic!("{variable}: {}: {e}", path.display()));
        Some(Checks {
            file: Mutex::new(file),
            start: Instant::now(),
        })
    }

    fn write(&self, line: std::fmt::Arguments) {
        let at = self.start.elapsed().as_secs_f64();
        writeln!(self.file.lock(), "{at:.4} {line}").ok();
    }
}

impl Log for Messages {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let (level, target) = (record.level(), record.target());
            match checks() {
                Some(checks) => checks.write(format_args!("{level} {target}: {}", record.args())),
                // Not `eprintln!`, which panics when nobody reads stderr any more.
                None => {
                    writeln!(std::io::stderr(), "{level} {target}: {}", record.args()).ok();
                }
            }
        }
    }

    fn flush(&self) {}
}

fn checks() -> Option<&'static Checks> {
    static CHECKS: OnceLock<Option<Checks>> = OnceLock::new();
    CHECKS
        .get_or_init(|| Checks::into_file_of("CLERSE_GPU_CHECKS"))
        .as_ref()
}

pub(crate) fn on() -> bool {
    checks().is_some()
}

pub(crate) fn note(line: std::fmt::Arguments) {
    if let Some(checks) = checks() {
        checks.write(line);
    }
}

pub(crate) fn instance_flags() -> wgpu::InstanceFlags {
    if log::set_logger(&Messages).is_ok() {
        log::set_max_level(LevelFilter::Warn);
    }
    if on() {
        wgpu::InstanceFlags::debugging().with_env()
    } else {
        wgpu::InstanceFlags::default()
    }
}

pub(crate) fn frame(scene: &Scene, number: u64) {
    if on() {
        note(format_args!(
            "frame {number}: {} quads, {} shadows, {} paths, {} underlines, {} letters, {} pictures",
            scene.quads.len(),
            scene.shadows.len(),
            scene.paths.len(),
            scene.underlines.len(),
            scene.monochrome_sprites.len(),
            scene.polychrome_sprites.len(),
        ));
    }
}

/// Called after each frame. Writes a line, in the words of our blade, when something has changed.
pub(crate) fn memory(device: &wgpu::Device) {
    static MEMORY: OnceLock<Option<(Checks, Mutex<String>)>> = OnceLock::new();
    let memory = MEMORY.get_or_init(|| {
        let file = Checks::into_file_of("CLERSE_GPU_MEMORY")?;
        Some((file, Mutex::default()))
    });
    let Some((file, last)) = memory else {
        return;
    };
    let Some(report) = device.generate_allocator_report() else {
        return;
    };
    let line = format!(
        "Memory: {} buffers and textures; {} KiB asked, {} KiB held in {} objects",
        report.allocations.len(),
        report.total_allocated_bytes / 1024,
        report.total_reserved_bytes / 1024,
        report.blocks.len(),
    );
    let mut last = last.lock();
    if *last != line {
        file.write(format_args!("{line}"));
        *last = line;
    }
}

pub(crate) fn instances(drawn: &Range<u32>, there: usize) {
    if on() && drawn.end as usize > there {
        log::error!("draws {drawn:?} of {there} that are there");
    }
}

/// What `fs_path_tile` reads for these tiles must be there: it goes through `curve_count` curves for each pixel.
pub(crate) fn path_tiles(
    paints: &[PathPaint],
    curves: &[PathCurve],
    tiles: &[PathTile],
) -> anyhow::Result<()> {
    for (i, tile) in tiles.iter().enumerate() {
        let end = u64::from(tile.curve_start) + u64::from(tile.curve_count);
        let numbers = [tile.top_left, tile.bottom_right, tile.reference];
        anyhow::ensure!(
            (tile.paint as usize) < paints.len()
                && end <= curves.len() as u64
                && numbers.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
            "path tile {i} reads what is not there ({} paints, {} curves): {tile:?}",
            paints.len(),
            curves.len(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, ContentMask, PaintedPath, PathBuilder, point, px, size};

    #[test]
    fn a_tile_past_the_curves_is_found() {
        let at = point(0., 0.);
        let (mut paints, mut curves, mut tiles) = (vec![], vec![], vec![]);
        let mut square = PathBuilder::fill();
        square.move_to(point(px(0.), px(0.)));
        square.line_to(point(px(9.), px(0.)));
        square.line_to(point(px(9.), px(9.)));
        square.close();
        let mask = ContentMask {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(9.), px(9.))),
        };
        PaintedPath::new(square.build().unwrap(), 1., mask, gpui::black().into()).append_to(
            &mut paints,
            &mut curves,
            &mut tiles,
        );
        assert!(path_tiles(&paints, &curves, &tiles).is_ok());
        let tile = PathTile {
            paint: 0,
            curve_start: 0,
            curve_count: 0,
            top_left: at,
            ..tiles[0]
        };
        let read = |tile| path_tiles(&paints[..1], &curves[..1], &[tile]).is_ok();
        assert!(read(PathTile {
            curve_count: 1,
            ..tile
        }));
        assert!(!read(PathTile {
            curve_count: 2,
            ..tile
        }));
        assert!(!read(PathTile {
            curve_start: u32::MAX,
            curve_count: 1,
            ..tile
        }));
        assert!(!read(PathTile { paint: 1, ..tile }));
    }
}
