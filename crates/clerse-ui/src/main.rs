//! Clerse GPUI client: argument parsing and app bootstrap. The window is a
//! `clerse_ui::app::Workbench`: live against the daemon socket by default, or a fixture
//! scene (`--fixture <name>`), or, in a build with `--features replay`, a recorded daemon
//! session (`--replay <tape>`, served on a private socket). The default build does not
//! contain the replay code: `--replay` there prints how to build it and exits. Everything
//! else lives in the library: model (`state`), scene (`derive`, `canvas::layout`,
//! `app::route`), views.

use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};

/// `--replay <tape>`: serve a recorded daemon session on a private socket and point this
/// process at it. The UI still talks NDJSON over a socket; only the peer is a tape.
/// `--speed <f>` plays it faster (default 1.0). Only built with `--features replay`.
#[cfg(feature = "replay")]
fn start_replay(tape: &str, speed: f32) -> std::io::Result<()> {
    let tape = clerse_tape::Tape::load(std::path::Path::new(tape))?;
    let socket = std::env::temp_dir().join(format!("clerse-replay-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket)?;
    // SAFETY: no other thread exists yet; `socket_path()` reads this later.
    unsafe { std::env::set_var("CLERSE_SOCKET", &socket) };
    std::thread::spawn(move || {
        if let Err(e) = clerse_tape::serve(tape, listener, speed) {
            eprintln!("clerse: replay ended: {e}");
        }
    });
    Ok(())
}

fn main() {
    clerse_ui::app::stats::mark_process_start();
    clerse_ui::app::gpu::narrow_drivers();
    clerse_ui::app::ui_map::from_env();
    let args: Vec<String> = std::env::args().collect();
    // Gallery fixtures show the theme components instead of a scene: page 0 canvas, page 1 menu.
    let mut gallery_page = None;
    // Menu and overlay fixtures open a `MenuView`.
    let mut menu = None;
    // `--fixture splash`: the empty canvas with the launch splash over it.
    let splash = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "splash"));
    // `--fixture canvas-add-menu`: the canvas with the rail's Add menu open.
    let add_menu = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-add-menu"));
    // `--fixture canvas-keys`: the canvas with the `?` keys sheet open.
    let keys_sheet = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-keys"));
    // `--fixture canvas-views`: the canvas with its chat's Views list open.
    let views_list = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-views"));
    // `--fixture canvas-btw`: the canvas with its chat's btw history open.
    let btw_history = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-btw"));
    // `--fixture canvas-expanded`: the canvas with its chat in full screen.
    let expanded = args.iter().position(|a| a == "--fixture").is_some_and(|i| {
        args.get(i + 1)
            .is_some_and(|n| n == "canvas-expanded" || n == "canvas-look-full")
    });
    // `--fixture canvas-look-full`: its finished turns' times and its edited reply.
    let look = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-look-full"));
    // `--fixture canvas-slash`: `/` typed in the composer, its list open.
    let slash = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-slash"));
    // `--fixture canvas-mention`: `@` typed in the composer, the daemon's files listed.
    let mention = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-mention"));
    // `--fixture canvas-draft`: a three-line draft in the composer.
    let draft = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-draft"));
    // `--fixture canvas-chips`: a file and pictures attached in the composer.
    let chips = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-chips"));
    // `--fixture picker-accounts`: the model picker open on the second account.
    let picker = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "picker-accounts"));
    // `--fixture sent-files`: the pictures of a sent message.
    let sent_files = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "sent-files"));
    // `--fixture canvas-plus`: the composer's `+` menu open.
    let plus = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-plus"));
    // `--fixture canvas-l3b`: hidden reply, edited reply, and permission card with reason box open.
    let l3b = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-l3b"));
    // `--fixture canvas-description`: the empty description row's field open.
    let describing = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-description"));
    // `--fixture canvas-note`: the caret in the note.
    let note = args
        .iter()
        .position(|a| a == "--fixture")
        .is_some_and(|i| args.get(i + 1).is_some_and(|n| n == "canvas-note"));
    // `--fixture canvas-agent-tabs`, `-full`, `canvas-agents-any-model`, `canvas-shell-tabs`,
    // `-ask`: a live model without a daemon, its agents or shells open.
    let sides = (args.iter().position(|a| a == "--fixture"))
        .and_then(|i| args.get(i + 1))
        .filter(|n| n.starts_with("canvas-agent") || n.starts_with("canvas-shell-"))
        .cloned();
    // `--fixture canvas-tiles-drag`, `canvas-tiles-views`: a tile in the hand.
    let carried = (args.iter().position(|a| a == "--fixture"))
        .and_then(|i| clerse_ui::fixtures::carried(args.get(i + 1)?));
    let fixture = args.iter().position(|a| a == "--fixture").and_then(|i| {
        let name = args.get(i + 1).cloned().unwrap_or_default();
        if let Some(p) = clerse_ui::fixtures::gallery_page(&name) {
            gallery_page = Some(p);
            return None;
        }
        if let Some(s) = clerse_ui::fixtures::menu::load(&name) {
            menu = Some(s);
            return None;
        }
        Some(clerse_ui::fixtures::load(&name).unwrap_or_else(|| {
            eprintln!(
                "clerse: unknown fixture {name:?}; valid: {}",
                clerse_ui::fixtures::all_names().join(", ")
            );
            std::process::exit(2);
        }))
    });
    #[cfg(not(feature = "replay"))]
    if args.iter().any(|a| a == "--replay") {
        eprintln!("clerse: --replay is not in this build; rebuild with `--features replay`");
        std::process::exit(2);
    }
    #[cfg(feature = "replay")]
    if let Some(i) = args.iter().position(|a| a == "--replay") {
        let tape = args.get(i + 1).cloned().unwrap_or_default();
        let speed = match args.iter().position(|a| a == "--speed") {
            Some(j) => match args.get(j + 1).and_then(|s| s.parse::<f32>().ok()) {
                Some(f) if f > 0.0 && f.is_finite() => f,
                _ => {
                    eprintln!("clerse: --speed needs a number > 0");
                    std::process::exit(2);
                }
            },
            None => 1.0,
        };
        if let Err(e) = start_replay(&tape, speed) {
            eprintln!("clerse: can't replay {tape:?}: {e}");
            std::process::exit(2);
        }
    }
    clerse_ui::app::gpu::with_fallback(Application::new)
        .with_assets(clerse_theme::Assets)
        .run(move |cx: &mut App| {
            clerse_theme::init(cx);
            clerse_theme::motion::follow_desktop(cx);
            // Opens at the mockups' 1600 x 1000; every screen fits any size down to the minimum
            // (`canvas::fit::{MIN_W, MIN_H}`).
            let (w, h) = (
                clerse_ui::canvas::fit::DESIGN_W,
                clerse_ui::canvas::fit::DESIGN_H,
            );
            let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Clerse".into()),
                    ..Default::default()
                }),
                app_id: Some("clerse".into()),
                window_min_size: Some(size(
                    px(clerse_ui::canvas::fit::MIN_W),
                    px(clerse_ui::canvas::fit::MIN_H),
                )),
                ..Default::default()
            };
            let opened = match fixture {
                _ if menu.is_some() => {
                    let scene = menu.take().expect("checked");
                    cx.open_window(options, |_, cx| {
                        cx.new(|_| clerse_ui::hub::view::MenuView::new(scene))
                    })
                    .map(|_| ())
                }
                _ if gallery_page.is_some() => {
                    let page = gallery_page.unwrap_or(0);
                    cx.open_window(options, |_, cx| {
                        cx.new(|_| clerse_theme::gallery::Gallery::new(page))
                    })
                    .map(|_| ())
                }
                _ if sides.is_some() => {
                    clerse_ui::app::bind_keys(cx);
                    cx.open_window(options, |window, cx| {
                        cx.new(|cx| {
                            use clerse_ui::{app::Workbench, fixtures};
                            if sides
                                .as_deref()
                                .is_some_and(|n| n.starts_with("canvas-shell-"))
                            {
                                let rights = sides.as_deref() == Some("canvas-shell-rights");
                                let model = match rights {
                                    true => fixtures::shells::old_rights(),
                                    false => fixtures::shells::model(),
                                };
                                let mut wb = Workbench::with_model(model, window, cx);
                                wb.show_shells(sides.as_deref() == Some("canvas-shell-ask"), cx);
                                return wb;
                            }
                            let model = match sides.as_deref() {
                                Some("canvas-agents-any-model") => fixtures::sides::any_model(),
                                _ => fixtures::sides::model(),
                            };
                            let mut wb = Workbench::with_model(model, window, cx);
                            wb.show_sides(sides.is_some_and(|n| n.ends_with("-full")));
                            wb
                        })
                    })
                    .map(|_| ())
                }
                Some(scene) => {
                    clerse_ui::app::bind_keys(cx);
                    cx.open_window(options, |window, cx| {
                        cx.new(|cx| {
                            let mut wb = clerse_ui::app::Workbench::new(scene, window, cx);
                            if splash {
                                // CLERSE_SPLASH_AT=<seconds>: hold one moment of the launch.
                                let at = std::env::var("CLERSE_SPLASH_AT")
                                    .ok()
                                    .and_then(|v| v.parse().ok());
                                wb.show_splash_at(at, cx);
                            }
                            if let Some((held, at, mark)) = carried {
                                wb.show_carried(held, at, mark, cx);
                            }
                            if add_menu {
                                wb.show_add_menu();
                            }
                            if views_list {
                                wb.show_views_list(clerse_ui::fixtures::views_rows());
                            }
                            if btw_history {
                                wb.show_btw_history(clerse_ui::fixtures::btw_rows());
                            }
                            if keys_sheet {
                                wb.show_keys_sheet();
                            }
                            if note {
                                wb.focus_first_note();
                            }
                            if expanded {
                                wb.show_expanded();
                            }
                            if slash {
                                wb.show_slash(window, cx);
                            }
                            if plus {
                                wb.show_plus(window, cx);
                            }
                            if picker {
                                wb.show_picker(window, cx);
                            }
                            if draft {
                                wb.show_draft(window, cx);
                            }
                            if chips {
                                wb.show_chips(cx);
                            }
                            if sent_files {
                                wb.show_sent_files(cx);
                            }
                            if l3b {
                                wb.show_l3b_states(window, cx);
                            }
                            if look {
                                wb.show_look_states(cx);
                            }
                            if describing {
                                wb.show_about_edit(window, cx);
                            }
                            if mention {
                                wb.show_mention(clerse_ui::fixtures::mention_files(), window, cx);
                            }
                            wb
                        })
                    })
                    .map(|_| ())
                }
                None => {
                    clerse_ui::app::bind_keys(cx);
                    cx.open_window(options, |window, cx| {
                        // TitlebarOptions alone leaves the title empty on Wayland.
                        window.set_window_title("Clerse");
                        cx.new(|cx| clerse_ui::app::Workbench::live(window, cx))
                    })
                    .map(|_| ())
                }
            };
            if let Err(e) = opened {
                eprintln!("clerse: can't open a window: {e}");
                cx.quit();
            }
            // Closing the window ends the app (Linux keeps running otherwise).
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
