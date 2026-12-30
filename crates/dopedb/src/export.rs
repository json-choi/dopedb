//! Saving the rows of a query as a CSV file.

use std::path::PathBuf;

use dopedb_core::model::DatabaseId;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{App, Window};
use tokio_util::sync::CancellationToken;

use crate::forms::show_error;
use crate::look;
use crate::services::Desk as _;

/// Ask where to, then write every row there, however many there are.
pub fn export_csv(
    database: DatabaseId,
    sql: String,
    name: &str,
    window: &mut Window,
    cx: &mut App,
) {
    struct Saving;

    let folder = std::env::home_dir()
        .map(|home| home.join("Downloads"))
        .filter(|folder| folder.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let chosen = cx.prompt_for_new_path(&folder, Some(&format!("{name}.csv")));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(file))) = chosen.await else {
                return;
            };
            let stop = CancellationToken::new();
            let saving = cx.update(|window, cx| {
                let stopper = stop.clone();
                let note = Notification::info(cx.say("CSV로 저장하는 중…", "Saving as CSV…"))
                    .id::<Saving>()
                    .autohide(false)
                    .action(move |_, _, cx| {
                        let stop = stopper.clone();
                        Button::new("stop-export")
                            .small()
                            .label(cx.say("중지", "Stop"))
                            .on_click(move |_, _, _| stop.cancel())
                    });
                window.push_notification(note, cx);
                let (core, file) = (cx.core(), file.clone());
                cx.work(async move { core.export(database, &sql, &file, &stop).await })
            });
            let Ok(saving) = saving else { return };
            let saved = saving.await;
            cx.update(|window, cx| {
                window.remove_notification::<Saving>(cx);
                match saved {
                    Ok(rows) => done(rows, file, window, cx),
                    Err(error) => show_error(&error, window, cx),
                }
            })
            .ok();
        })
        .detach();
}

fn done(rows: u64, file: PathBuf, window: &mut Window, cx: &mut App) {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let rows = look::rows(rows, cx);
    let message = cx.say(
        format!("{name} 파일에 {rows}을 저장했습니다."),
        format!("Saved {rows} to {name}."),
    );
    let note = Notification::success(message).action(move |_, _, cx| {
        let file = file.clone();
        Button::new("reveal")
            .small()
            .label(cx.say("파일 보기", "Show file"))
            .on_click(move |_, _, cx| cx.reveal_path(&file))
    });
    window.push_notification(note, cx);
}
