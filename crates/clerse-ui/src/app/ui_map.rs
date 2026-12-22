//! `CLERSE_UI_MAP=<path>`: a test-only map of the last drawn frame, so scripts find what they
//! click by name (`dev/scripts/lib/drive.sh`: `at`, `click_on`, `wait_for`) instead of by pixel.
//!
//! One JSON object, replaced whole (written beside, then renamed) when a drawn frame differs from it:
//! - `marks`: every element named with `debug_selector`, in paint order: `name`, `path` (the named
//!   elements around it, then itself, joined by `/`), and `x`, `y`, `w`, `h`, the part that shows,
//!   in window px (`w` or `h` 0: scrolled or clipped away); `bounds` `[x, y, w, h]`, the whole box,
//!   and `opacity` as drawn, its parents' included. These are the names the gpui tests use.
//! - `windows`: each window on the canvas: `id`, `kind`, `title`, its `chat` (none: loose),
//!   `selected`, `expanded`, and `mark`, its name among the marks.
//! - `sections`: each chat's section: `chat`, `title`, `mark`; `size`: the window; `cam`
//!   `[x, y]`, where the canvas' origin is in the window, and `zoom`: both as drawn; `view`:
//!   `Canvas` or `Menu`; `moving`: a glide, an eased pan or a fade still
//!   runs, or a window plays out a `/clear` or a fold; `typing`:
//!   the window whose composer has the keyboard (none: null).
//!
//! Unset, nothing here runs: no name is made ([`gpui::marks_on`]) and nothing is written.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui::{Bounds, Mark, Pixels, Size};
use serde_json::{Value, json};

use crate::canvas::paint::Camera;
use crate::canvas::scene::{Scene, WinId};

/// What the workbench knows of the frame it renders ([`scene`]).
static SCENE: Mutex<Value> = Mutex::new(Value::Null);

/// Start the map when the environment asks for one. Before the first window opens.
pub fn from_env() {
    let Some(path) = std::env::var_os("CLERSE_UI_MAP").filter(|p| !p.is_empty()) else {
        return;
    };
    let path = PathBuf::from(path);
    let last = Mutex::new(String::new());
    gpui::on_marks(move |marks, size| {
        let scene = SCENE.lock().unwrap_or_else(|e| e.into_inner());
        let now = map(&scene, marks, size).to_string();
        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
        if *last != now {
            match write(&path, &now) {
                Ok(()) => *last = now,
                Err(e) => eprintln!("clerse: CLERSE_UI_MAP {}: {e}", path.display()),
            }
        }
    });
}

/// Tell the map what this frame shows, while there is a map. `moving`: it is not at rest yet;
/// `typing`: the window whose composer has the keyboard.
pub fn scene(
    scene: &Scene,
    view: &impl std::fmt::Debug,
    cam: Camera,
    moving: bool,
    typing: Option<WinId>,
) {
    if gpui::marks_on() {
        let mut now = facts(scene, view, cam, moving);
        now["typing"] = json!(typing);
        *SCENE.lock().unwrap_or_else(|e| e.into_inner()) = now;
    }
}

fn facts(scene: &Scene, view: &impl std::fmt::Debug, cam: Camera, moving: bool) -> Value {
    let chat = |section| {
        let s = scene.sections.iter().find(|s| Some(s.id) == section)?;
        s.tiled.as_ref().map(|t| t.chat)
    };
    let windows: Vec<Value> = (scene.windows.iter())
        .map(|w| {
            json!({
                "id": w.id,
                "mark": format!("win-{}", w.id),
                "kind": w.pane.map_or(format!("{:?}", w.kind), |p| format!("{p:?}")),
                "title": w.title,
                "chat": chat(w.section),
                "selected": scene.selected == Some(w.id),
                "expanded": scene.expanded.is_some_and(|e| e.win == w.id),
            })
        })
        .collect();
    let sections: Vec<Value> = (scene.sections.iter())
        .filter_map(|s| {
            let chat = s.tiled.as_ref()?.chat;
            Some(json!({ "chat": chat, "title": s.label, "mark": section_mark(chat) }))
        })
        .collect();
    json!({
        "view": format!("{view:?}"),
        "cam": [tenths(cam.pan.x), tenths(cam.pan.y)],
        "zoom": cam.zoom,
        "moving": moving,
        "windows": windows,
        "sections": sections,
    })
}

/// The name of a chat's section on the canvas.
pub fn section_mark(chat: clerse_protocol::NodeId) -> String {
    format!("chat-section-{chat}")
}

fn map(scene: &Value, marks: &[Mark], size: Size<Pixels>) -> Value {
    let mut around: Vec<&str> = vec![];
    let marks: Vec<Value> = (marks.iter())
        .map(|m| {
            around.truncate(m.depth);
            around.push(&m.name);
            let Bounds { origin, size } = m.visible;
            let whole = m.bounds;
            json!({
                "name": m.name,
                "path": around.join("/"),
                "x": round(origin.x),
                "y": round(origin.y),
                "w": round(size.width).max(0.),
                "h": round(size.height).max(0.),
                "bounds": [
                    round(whole.origin.x),
                    round(whole.origin.y),
                    round(whole.size.width),
                    round(whole.size.height),
                ],
                "opacity": (f64::from(m.opacity) * 1000.).round() / 1000.,
            })
        })
        .collect();
    let mut out = scene.as_object().cloned().unwrap_or_default();
    out.insert(
        "size".into(),
        json!([round(size.width), round(size.height)]),
    );
    out.insert("marks".into(), marks.into());
    out.into()
}

/// Tenths of a px: finer differences are not worth a new file.
fn round(p: Pixels) -> f64 {
    tenths(f32::from(p))
}

fn tenths(v: f32) -> f64 {
    (f64::from(v) * 10.).round() / 10.
}

/// Replace the file in one step, so a reader never sees half a map.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".tmp");
    std::fs::write(&beside, text)?;
    std::fs::rename(&beside, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn mark(name: &str, depth: usize, x: f32) -> Mark {
        let bounds = Bounds::new(point(px(x), px(20.)), size(px(30.), px(10.04)));
        Mark {
            name: name.into(),
            depth,
            bounds,
            visible: bounds,
            opacity: 1.,
        }
    }

    /// Two Views windows both have a `views-win-tab`: the path tells them apart.
    #[test]
    fn a_mark_is_placed_by_the_named_elements_around_it() {
        let marks = [
            mark("chat-section-1", 0, 0.),
            mark("views-win-1-1", 1, 10.),
            mark("views-win-tab", 2, 11.),
            mark("views-win-1-2", 1, 50.),
            mark("views-win-tab", 2, 51.),
            mark("bar-ZoomIn", 0, 90.),
        ];
        let m = map(
            &json!({ "moving": false }),
            &marks,
            size(px(1600.), px(1000.)),
        );
        let paths: Vec<&str> = (m["marks"].as_array().unwrap().iter())
            .map(|m| m["path"].as_str().unwrap())
            .collect();
        assert_eq!(
            paths,
            [
                "chat-section-1",
                "chat-section-1/views-win-1-1",
                "chat-section-1/views-win-1-1/views-win-tab",
                "chat-section-1/views-win-1-2",
                "chat-section-1/views-win-1-2/views-win-tab",
                "bar-ZoomIn",
            ]
        );
        assert_eq!(m["marks"][2]["x"], 11.);
        assert_eq!(m["marks"][2]["h"], 10.);
        assert_eq!(
            (&m["moving"], &m["size"][0]),
            (&json!(false), &json!(1600.))
        );
    }

    /// A half faded element with its left part scrolled away: what shows, the whole box, the fade.
    #[test]
    fn a_mark_tells_its_whole_box_and_its_opacity() {
        let whole = mark("msg-1", 0, -10.);
        let shows = Bounds::new(point(px(0.), px(20.)), size(px(20.), px(10.04)));
        let m = map(
            &json!({}),
            &[Mark {
                visible: shows,
                opacity: 0.12345,
                ..whole
            }],
            size(px(1600.), px(1000.)),
        );
        let m = &m["marks"][0];
        assert_eq!((&m["x"], &m["w"]), (&json!(0.), &json!(20.)));
        assert_eq!(m["bounds"], json!([-10., 20., 30., 10.]));
        assert_eq!(m["opacity"], 0.123);
    }

    #[test]
    fn the_file_is_replaced_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map.json");
        write(&path, "one, the longer").unwrap();
        write(&path, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
