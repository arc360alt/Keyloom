//! Keyloom: a Material Design keyboard configurator (keys, lighting, macros) for Skyloong / GK6X, Royal Kludge,
//! Redragon, Razer (OpenRazer), Logitech (Solaar) and QMK / VIA keyboards.

mod app;
mod assets;
mod bridge;
mod controls;
mod device_view;
mod hw_view;
mod settings_view;
mod setup;
mod text_input;
mod theme;
mod ui;
mod widgets;

use gpui::{App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--setup") {
        std::process::exit(headless_setup(args.get(i + 1).map(String::as_str).unwrap_or("official")));
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Keyloom {}\n\nUsage: keyloom [--setup official|light|backend]\n\n  --setup  download the backend and keyboard data without opening the window", env!("CARGO_PKG_VERSION"));
        return;
    }
    Application::new().with_assets(assets::Assets).run(|cx: &mut App| {
        if let Err(e) = cx.text_system().add_fonts(assets::FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect()) {
            eprintln!("couldn't load Roboto: {e}");
        }
        text_input::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1360.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some("Keyloom".into()), ..Default::default() }),
                app_id: Some("keyloom".into()),
                window_min_size: Some(size(px(980.), px(640.))),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| app::Studio::new(window, cx)),
        )
        .expect("couldn't open the window");
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// `keyloom --setup official|light|backend`: the same downloads as the setup card, in a terminal.
fn headless_setup(kind: &str) -> i32 {
    let kind = match kind {
        "light" => app::SetupKind::Light,
        "backend" => app::SetupKind::Backend,
        _ => app::SetupKind::Official,
    };
    let Some((python, version)) = setup::python() else {
        eprintln!("Python 3 not found");
        return 1;
    };
    if !setup::python_ok(&version) {
        eprintln!("Python {version} is too old (3.11 or newer needed)");
        return 1;
    }
    let paths = setup::Paths::new();
    let progress: setup::SharedProgress = Default::default();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let printer = {
        let progress = progress.clone();
        let done = done.clone();
        std::thread::spawn(move || {
            let mut last = String::new();
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                let g = progress.lock().unwrap().clone();
                let line = match g.total {
                    Some(t) => format!("{} — {:.0} %", g.step, g.done as f64 * 100. / t.max(1) as f64),
                    None => g.step.clone(),
                };
                if line != last && !line.is_empty() {
                    println!("{line}");
                    last = line;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        })
    };
    let r = app::do_setup(&paths, &python, kind, None, &progress);
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = printer.join();
    match r {
        Ok(msg) => {
            println!("{msg}");
            0
        }
        Err(e) => {
            eprintln!("setup failed: {e:#}");
            1
        }
    }
}
