//! Clerse: two files for whoever measures or checks the drawing. `CLERSE_GPU_MEMORY=<file>`: each buffer and texture as it is
//! made, and what the allocator holds of the driver by then (blade's messages). `CLERSE_GPU_CHECKS=<file>`: draws with the
//! Vulkan validation layer, if it is there, and writes what it finds, and each frame.

use crate::Scene;
use log::{LevelFilter, Log, Metadata, Record};
use parking_lot::Mutex;
use std::{env, fs::File, io::Write as _, sync::OnceLock, time::Instant};

struct Messages {
    file: Mutex<File>,
    start: Instant,
    checks: bool,
}

impl Messages {
    fn write(&self, line: std::fmt::Arguments) {
        let at = self.start.elapsed().as_secs_f64();
        writeln!(self.file.lock(), "{at:.4} {line}").ok();
    }
}

impl Log for Messages {
    fn enabled(&self, metadata: &Metadata) -> bool {
        let of_drawing = ["blade_graphics", "gpui::platform::blade", "naga", "vulkan"];
        of_drawing
            .iter()
            .any(|target| metadata.target().starts_with(target))
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let (level, target) = (record.level(), record.target());
            self.write(format_args!("{level} {target}: {}", record.args()));
        }
    }

    fn flush(&self) {}
}

fn messages() -> Option<&'static Messages> {
    static MESSAGES: OnceLock<Option<Messages>> = OnceLock::new();
    MESSAGES
        .get_or_init(|| {
            let checks = env::var_os("CLERSE_GPU_CHECKS");
            let path = checks
                .clone()
                .or_else(|| env::var_os("CLERSE_GPU_MEMORY"))?;
            let file = File::create(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            Some(Messages {
                file: Mutex::new(file),
                start: Instant::now(),
                checks: checks.is_some(),
            })
        })
        .as_ref()
}

/// Begins to write, if one of the two is asked for. Says whether to draw with the validation layer.
pub(super) fn start() -> bool {
    let Some(messages) = messages() else {
        return false;
    };
    if log::set_logger(messages).is_ok() {
        log::set_max_level(match messages.checks {
            true => LevelFilter::Warn,
            false => LevelFilter::Info,
        });
    }
    messages.checks
}

pub(super) fn frame(scene: &Scene, number: u64) {
    if let Some(messages) = messages().filter(|messages| messages.checks) {
        let drawn = &scene.drawn;
        messages.write(format_args!(
            "frame {number}: {} quads, {} shadows, {} paths, {} underlines, {} letters, {} pictures",
            drawn.quads.len(),
            drawn.shadows.len(),
            drawn.paths.len(),
            drawn.underlines.len(),
            drawn.monochrome_sprites.len(),
            drawn.polychrome_sprites.len(),
        ));
    }
}
