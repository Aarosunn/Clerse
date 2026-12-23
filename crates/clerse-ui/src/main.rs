//! Clerse GPUI client: argument parsing and app bootstrap. The window is a
//! `clerse_ui::app::Workbench`: live against the daemon socket by default, on the canvas of the
//! folder it is started in (`clerse_ui::args`), or a fixture scene (`--fixture <name>`), or, in a build with `--features replay`, a recorded daemon
//! session (`--replay <tape>`, served on a private socket). The default build does not
//! contain the replay code: `--replay` there prints how to build it and exits. Everything
//! else lives in the library: model (`state`), scene (`derive`, `canvas::layout`,
//! `app::route`), views.

use clerse_ui::args::{self, Asked};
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

/// Say what is wrong with the command line, and end.
fn wrong(why: &str) -> ! {
    eprintln!("clerse: {why}");
    std::process::exit(2);
}

/// Text asked for on the command line. Nobody reads it when the pipe is closed: no error.
fn say(text: &str) {
    use std::io::Write;
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn main() {
    clerse_ui::app::stats::mark_process_start();
    let args = match args::parse(std::env::args_os().skip(1)) {
        Ok(Asked::Help) => return say(args::HELP),
        Ok(Asked::Version) => return say(concat!("clerse ", env!("CARGO_PKG_VERSION"), "\n")),
        Ok(Asked::Run(args)) => args,
        Err(why) => wrong(&why),
    };
    let home = std::env::home_dir();
    let start = match args.start(std::env::current_dir(), home.as_deref()) {
        Ok(start) => start,
        Err(why) => wrong(&why),
    };
    clerse_ui::app::gpu::narrow_drivers();
    clerse_ui::app::ui_map::from_env();
    // Gallery fixtures show the theme components instead of a scene: page 0 canvas, page 1 menu.
    let mut gallery_page = None;
    // Menu and overlay fixtures open a `MenuView`.
    let mut menu = None;
    let shows = |name: &str| args.fixture.as_deref() == Some(name);
    // The empty canvas with the launch splash over it.
    let splash = shows("splash");
    // The canvas with the rail's Add menu open.
    let add_menu = shows("canvas-add-menu");
    // The canvas with the `?` keys sheet open.
    let keys_sheet = shows("canvas-keys");
    // The canvas with its chat's Views list open.
    let views_list = shows("canvas-views");
    // The canvas with its chat's btw history open.
    let btw_history = shows("canvas-btw");
    // Its finished turns' times and its edited reply, in full screen.
    let look = shows("canvas-look-full");
    // The canvas with its chat in full screen.
    let expanded = look || shows("canvas-expanded");
    // `/` typed in the composer, its list open.
    let slash = shows("canvas-slash");
    // `@` typed in the composer, the daemon's files listed.
    let mention = shows("canvas-mention");
    // A three-line draft in the composer.
    let draft = shows("canvas-draft");
    // A file and pictures attached in the composer.
    let chips = shows("canvas-chips");
    // The model picker open on the second account.
    let picker = shows("picker-accounts");
    // The pictures of a sent message.
    let sent_files = shows("sent-files");
    // The composer's `+` menu open.
    let plus = shows("canvas-plus");
    // Hidden reply, edited reply, and permission card with reason box open.
    let l3b = shows("canvas-l3b");
    // The empty description row's field open.
    let describing = shows("canvas-description");
    // The caret in the note.
    let note = shows("canvas-note");
    // `canvas-agent-tabs`, `-full`, `canvas-agents-any-model`, `canvas-shell-tabs`, `-ask`: a live
    // model without a daemon, its agents or shells open.
    let sides = (args.fixture.clone())
        .filter(|n| n.starts_with("canvas-agent") || n.starts_with("canvas-shell-"));
    // `canvas-tiles-drag`, `canvas-tiles-views`: a tile in the hand.
    let carried = (args.fixture.as_deref()).and_then(clerse_ui::fixtures::carried);
    let fixture = args.fixture.as_deref().and_then(|name| {
        if let Some(p) = clerse_ui::fixtures::gallery_page(name) {
            gallery_page = Some(p);
            return None;
        }
        if let Some(s) = clerse_ui::fixtures::menu::load(name) {
            menu = Some(s);
            return None;
        }
        Some(clerse_ui::fixtures::load(name).unwrap_or_else(|| {
            let valid = clerse_ui::fixtures::all_names().join(", ");
            wrong(&format!("unknown fixture {name:?}; valid: {valid}"))
        }))
    });
    #[cfg(not(feature = "replay"))]
    if args.replay.is_some() {
        wrong("--replay is not in this build; rebuild with `--features replay`");
    }
    #[cfg(feature = "replay")]
    if let Some(tape) = &args.replay
        && let Err(e) = start_replay(tape, args.speed.unwrap_or(1.))
    {
        wrong(&format!("can't replay {tape:?}: {e}"));
    }
    clerse_ui::app::gpu::with_fallback(Application::new)
        .with_assets(clerse_theme::Assets)
        .run(move |cx: &mut App| {
            clerse_theme::init(cx);
            clerse_theme::motion::follow_desktop(cx);
            clerse_ui::app::memory::give_back(cx);
            clerse_ui::app::signals::quit_when_told(cx);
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
                        cx.new(|cx| clerse_ui::app::Workbench::live(start, window, cx))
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
