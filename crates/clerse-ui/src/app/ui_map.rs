//! `CLERSE_UI_MAP=<path>`: a map of the last drawn frame, by which scripts find what they click
//! (`dev/scripts/lib/drive.sh`). In window px; of a mark `x`, `y`, `w`, `h` are the part that shows
//! (0: scrolled or clipped away), `bounds` the whole box.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui::{Bounds, Mark, Pixels, Size};
use serde_json::{Value, json};

use crate::canvas::paint::Camera;
use crate::canvas::scene::{Scene, WinId};

static SCENE: Mutex<Value> = Mutex::new(Value::Null);
static CARD_TAKES_KEYS: Mutex<bool> = Mutex::new(false);

pub fn from_env() {
    let Some(path) = std::env::var_os("CLERSE_UI_MAP").filter(|p| !p.is_empty()) else {
        return;
    };
    let path = PathBuf::from(path);
    let last = Mutex::new(String::new());
    gpui::on_marks(move |marks, size| {
        let scene = SCENE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = map(&scene, marks, size).to_string();
        let mut last = last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last != now {
            match write(&path, &now) {
                Ok(()) => *last = now,
                Err(e) => eprintln!("clerse: CLERSE_UI_MAP {}: {e}", path.display()),
            }
        }
    });
}

pub fn card_takes_keys(now: bool) {
    *CARD_TAKES_KEYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = now;
}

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
        *SCENE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = now;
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

pub fn section_mark(chat: clerse_protocol::NodeId) -> String {
    format!("chat-section-{chat}")
}

fn map(scene: &Value, marks: &[Mark], size: Size<Pixels>) -> Value {
    let mut around: Vec<&str> = vec![];
    let marks: Vec<Value> = (marks.iter())
        .filter_map(|m| {
            around.truncate(m.depth);
            around.push(&m.name);
            let only_a_path = m.bounds.size == Size::default();
            if only_a_path {
                return None;
            }
            let Bounds { origin, size } = m.visible;
            let whole = m.bounds;
            Some(json!({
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
            }))
        })
        .collect();
    let mut out = scene.as_object().cloned().unwrap_or_default();
    out.insert(
        "size".into(),
        json!([round(size.width), round(size.height)]),
    );
    out.insert("marks".into(), marks.into());
    let card = *CARD_TAKES_KEYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    out.insert("card_takes_keys".into(), card.into());
    out.into()
}

fn round(p: Pixels) -> f64 {
    tenths(f32::from(p))
}

fn tenths(v: f32) -> f64 {
    (f64::from(v) * 10.).round() / 10.
}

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

    #[test]
    fn a_name_without_a_size_only_stands_in_the_path() {
        let mut section = mark("chat-section-1", 0, 0.);
        section.bounds = Bounds::default();
        let marks = [section, mark("gutter-0", 1, 10.)];
        let m = map(&json!({}), &marks, size(px(1600.), px(1000.)));
        assert_eq!(m["marks"].as_array().unwrap().len(), 1);
        assert_eq!(m["marks"][0]["path"], "chat-section-1/gutter-0");
    }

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

    #[test]
    fn the_map_says_when_a_card_takes_keys() {
        let says = || map(&json!({}), &[], size(px(1.), px(1.)))["card_takes_keys"].clone();
        card_takes_keys(true);
        assert_eq!(says(), json!(true));
        card_takes_keys(false);
        assert_eq!(says(), json!(false));
    }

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
