//! The DopeDB desktop app.
//!
//! The screens live here; everything they do goes through `dopedb-core`, which also
//! answers the AI tools of the person who runs the app.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod activity;
mod ai_page;
mod approvals;
mod board;
mod bring;
mod completion;
mod confirm;
mod database_form;
mod explorer;
mod export;
mod forms;
mod grid;
mod look;
mod palette;
mod problem;
mod services;
mod settings;
mod shell;
mod sql_tab;
mod table_tab;
mod work;

use dopedb_core::ai::Ai;
use dopedb_core::app::App as Core;
use dopedb_core::error::Error;
use dopedb_core::paths::Paths;
use dopedb_core::text::Lang;
use gpui_kit::component::{ThemeMode, TitleBar};
use gpui_kit::{AppContext as _, TaskExt as _, WindowBounds, WindowOptions, px, size};
use tokio::runtime::Runtime;

use problem::Problem;
use services::{Library, Opened, Saved};
use shell::Shell;

fn main() {
    let opened = open();
    gpui_kit::application()
        .with_assets(look::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_app_identity("dev.dopedb.desktop", "DopeDB");
            let (opened, saved, mode) = match opened {
                Ok(opened) => opened,
                Err(error) => {
                    look::dress(None, cx);
                    cx.on_window_closed(|cx, _| cx.quit()).detach();
                    let options = WindowOptions {
                        window_bounds: Some(WindowBounds::centered(
                            None,
                            size(px(480.), px(260.)),
                            cx,
                        )),
                        is_resizable: false,
                        ..TitleBar::window_options()
                    };
                    let lang = system_lang();
                    gpui_kit::open_window(options, cx, move |_, cx| {
                        cx.new(|_| Problem { error, lang })
                    })
                    .detach_and_log_err(cx);
                    cx.activate(true);
                    return;
                }
            };
            look::dress(mode, cx);
            let lang = opened.lang;
            services::start(opened, cx);
            services::set_lang(lang, cx);
            shell::bind(cx);
            shell::set_menus(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1240.), px(800.)), cx)),
                window_min_size: Some(size(px(860.), px(560.))),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| Shell::open(saved, window, cx))
                .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// Open the app's own data, and start answering the AI tools on this computer.
fn open() -> Result<(Opened, Saved, Option<ThemeMode>), Error> {
    let runtime = Runtime::new()?;
    let paths = Paths::system()?;
    let (core, ai, library, saved, lang, mode) = runtime.block_on(async {
        let core = Core::open(&paths).await?;
        let ai = Ai::new(core.clone());
        let library = Library::read(&core).await?;
        let saved = Saved::read(&core).await?;
        let lang = match core.store().setting("language").await?.as_deref() {
            Some("ko") => Lang::Ko,
            Some("en") => Lang::En,
            _ => system_lang(),
        };
        let mode = match core.store().setting("theme").await?.as_deref() {
            Some("light") => Some(ThemeMode::Light),
            Some("dark") => Some(ThemeMode::Dark),
            _ => None,
        };
        let listener = ai.listen(paths.root()).await?;
        let answering = ai.clone();
        tokio::spawn(async move { answering.serve(listener).await });
        Ok::<_, Error>((core, ai, library, saved, lang, mode))
    })?;
    let opened = Opened {
        runtime,
        core,
        ai,
        paths,
        library,
        lang,
    };
    Ok((opened, saved, mode))
}

/// The language of the system, which an app opened from the Dock cannot see in its
/// environment.
fn system_lang() -> Lang {
    Lang::from_locale(&sys_locale::get_locale().unwrap_or_default())
}
