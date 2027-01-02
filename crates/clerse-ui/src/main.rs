use clerse_theme::sprig::{self, AppHalf};
use clerse_ui::app::Workbench;
use clerse_ui::app::machines::{self, Machine};
use clerse_ui::args::{self, Asked};
use gpui::{
    App, AppContext, Bounds, Context, Task, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, px, size,
};
use std::fmt::Display;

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

type Open = fn(&mut Workbench, &mut Window, &mut Context<Workbench>);

const OPENS: &[(&str, Open)] = &[
    ("splash", |wb, _, cx| {
        let at = std::env::var("CLERSE_SPLASH_AT")
            .ok()
            .and_then(|v| v.parse().ok());
        wb.show_splash_at(at, cx);
    }),
    ("canvas-add-menu", |wb, _, _| wb.show_add_menu()),
    ("canvas-views", |wb, _, _| {
        wb.show_views_list(clerse_ui::fixtures::views_rows());
    }),
    ("canvas-btw", |wb, _, _| {
        wb.show_btw_history(clerse_ui::fixtures::btw_rows());
    }),
    ("canvas-keys", |wb, _, _| wb.show_keys_sheet()),
    ("canvas-note", |wb, _, _| wb.focus_first_note()),
    ("canvas-expanded", |wb, _, _| wb.show_expanded()),
    ("canvas-look-full", |wb, _, cx| {
        wb.show_expanded();
        wb.show_look_states(cx);
    }),
    ("canvas-slash", |wb, window, cx| wb.show_slash(window, cx)),
    ("canvas-plus", |wb, window, cx| wb.show_plus(window, cx)),
    ("picker-accounts", |wb, window, cx| {
        wb.show_picker(window, cx);
    }),
    ("canvas-draft", |wb, window, cx| wb.show_draft(window, cx)),
    ("canvas-chips", |wb, _, cx| wb.show_chips(cx)),
    ("sent-files", |wb, _, cx| wb.show_sent_files(cx)),
    ("canvas-terminal-windows", |wb, window, cx| {
        wb.show_printed(
            clerse_ui::fixtures::terminal::RECORDED.as_bytes(),
            window,
            cx,
        );
    }),
    ("canvas-l3b", |wb, window, cx| {
        wb.show_l3b_states(window, cx);
    }),
    ("canvas-description", |wb, window, cx| {
        wb.show_about_edit(window, cx);
    }),
    ("canvas-mention", |wb, window, cx| {
        wb.show_mention(clerse_ui::fixtures::mention_files(), window, cx);
    }),
];

const BUNDLED_SPRIGS: &[AppHalf] = &[];

fn wrong(why: &str) -> ! {
    eprintln!("clerse: {why}");
    std::process::exit(2);
}

fn say(text: &str) {
    use std::io::Write;
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn far(args: &args::Args) -> Result<Option<Machine>, String> {
    let Some(name) = std::env::var_os("CLERSE_MACHINE").filter(|name| !name.is_empty()) else {
        return Ok(None);
    };
    if args.fixture.is_some() || args.replay.is_some() {
        return Ok(None);
    }
    if let Some(folder) = &args.folder {
        return Err(format!(
            "CLERSE_MACHINE is set, and {folder:?} is a folder here: leave one out"
        ));
    }
    machines::named(&machines::path(), &name.to_string_lossy()).map(Some)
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
    let far = match far(&args) {
        Ok(far) => far,
        Err(why) => wrong(&why),
    };
    let start = match &far {
        Some(_) => args::Start::Home,
        None => start,
    };
    let data_dir = clerse_protocol::data_dir();
    let off = sprig::switched_off(&data_dir, |why| eprintln!("clerse: {why}"));
    sprig::start(BUNDLED_SPRIGS, &off);
    clerse_ui::app::gpu::narrow_drivers();
    clerse_ui::app::ui_map::from_env();
    let mut gallery_page = None;
    let mut menu = None;
    let shows = |name: &str| args.fixture.as_deref() == Some(name);
    let opens = OPENS
        .iter()
        .find(|(name, _)| shows(name))
        .map(|&(_, open)| open);
    let sides = (args.fixture.clone())
        .filter(|n| n.starts_with("canvas-agent") || n.starts_with("canvas-shell-"));
    let carried = (args.fixture.as_deref()).and_then(clerse_ui::fixtures::carried);
    let one_terminal = (args.fixture.as_deref()).is_some_and(clerse_ui::fixtures::terminal::shows);
    let fixture = args.fixture.as_deref().and_then(|name| {
        if one_terminal {
            return None;
        }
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
    gpui::Application::new_inaccessible(gpui_platform::current_platform(false))
        .with_assets(clerse_theme::Assets)
        .run(move |cx: &mut App| {
            clerse_theme::init(cx);
            cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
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
                inactive_frame_interval: None,
                low_power_frame_interval: None,
                window_min_size: Some(size(
                    px(clerse_ui::canvas::fit::MIN_W),
                    px(clerse_ui::canvas::fit::MIN_H),
                )),
                ..Default::default()
            };
            match fixture {
                _ if menu.is_some() => {
                    let scene = menu.take().expect("checked");
                    let opened = cx.open_window(options, |_, cx| {
                        cx.new(|_| clerse_ui::hub::view::MenuView::new(scene))
                    });
                    or_quit(opened, cx);
                }
                _ if gallery_page.is_some() => {
                    let page = gallery_page.unwrap_or(0);
                    let opened = cx.open_window(options, move |_, cx| {
                        cx.new(|_| clerse_theme::gallery::Gallery::new(page))
                    });
                    or_quit(opened, cx);
                }
                _ if one_terminal => {
                    clerse_ui::app::bind_keys(cx);
                    let opened = cx.open_window(options, |window, cx| {
                        cx.new(|cx| clerse_ui::fixtures::terminal::OneCard::new(window, cx))
                    });
                    or_quit(opened, cx);
                }
                _ if sides.is_some() => {
                    clerse_ui::app::bind_keys(cx);
                    let opened = cx.open_window(options, move |window, cx| {
                        cx.new(|cx| {
                            use clerse_ui::fixtures;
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
                    });
                    or_quit(opened, cx);
                }
                Some(scene) => {
                    clerse_ui::app::bind_keys(cx);
                    let opened = cx.open_window(options, move |window, cx| {
                        cx.new(|cx| {
                            let mut wb = Workbench::new(scene, window, cx);
                            if let Some(open) = opens {
                                open(&mut wb, window, cx);
                            }
                            if let Some((held, at, mark)) = carried {
                                wb.show_carried(held, at, mark, cx);
                            }
                            wb
                        })
                    });
                    or_quit(opened, cx);
                }
                None => {
                    clerse_ui::app::bind_keys(cx);
                    let opened = cx.open_window(options, move |window, cx| {
                        // gpui leaves out the title of `TitlebarOptions` on Wayland.
                        window.set_window_title("Clerse");
                        cx.new(|cx| clerse_ui::app::Workbench::live(start, far, window, cx))
                    });
                    or_quit(opened, cx);
                }
            }
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}

fn or_quit<V: 'static, E: Display + 'static>(
    opened: Task<Result<WindowHandle<V>, E>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            clerse_ui::app::gpu::start_again_on_every_driver();
            eprintln!("clerse: can't open a window: {e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
