//! Command line and app bootstrap: the live app, a fixture scene (`--fixture <name>`) or, in a
//! build with `--features replay`, a recorded daemon session (`--replay <tape>`).

use clerse_ui::args::{self, Asked};
use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};

/// Serves the tape on a private socket and points this process at it, so the UI still talks to a
/// socket.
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

fn wrong(why: &str) -> ! {
    eprintln!("clerse: {why}");
    std::process::exit(2);
}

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
    let mut gallery_page = None;
    let mut menu = None;
    let shows = |name: &str| args.fixture.as_deref() == Some(name);
    let splash = shows("splash");
    let add_menu = shows("canvas-add-menu");
    let keys_sheet = shows("canvas-keys");
    let views_list = shows("canvas-views");
    let btw_history = shows("canvas-btw");
    let look = shows("canvas-look-full");
    let expanded = look || shows("canvas-expanded");
    let slash = shows("canvas-slash");
    let mention = shows("canvas-mention");
    let draft = shows("canvas-draft");
    let chips = shows("canvas-chips");
    let picker = shows("picker-accounts");
    let sent_files = shows("sent-files");
    let plus = shows("canvas-plus");
    let l3b = shows("canvas-l3b");
    let describing = shows("canvas-description");
    let note = shows("canvas-note");
    let sides = (args.fixture.clone())
        .filter(|n| n.starts_with("canvas-agent") || n.starts_with("canvas-shell-"));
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
                                // Seconds into the launch: holds that moment.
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
                        // gpui 0.2.2 leaves out the title of `TitlebarOptions` on Wayland.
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
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
