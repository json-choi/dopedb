//! Bringing over the connections of DopeDB 0.8 and earlier. The person sees where each
//! one will go before anything is added.

use dopedb_core::import::{self, Old};
use dopedb_core::model::Environment;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, px, rems,
};

use dopedb_core::error::Error;

use crate::forms::{choice_in, dialog_buttons, no_enter, show_error};
use crate::look::{engine_mark, error_box, listing, note};
use crate::services::Desk as _;
use crate::shell::{Go, Page, go};

pub struct Bring {
    rows: Vec<Row>,
    busy: bool,
    error: Option<Error>,
}

struct Row {
    old: Old,
    project: String,
    environment: Option<Environment>,
    chosen: bool,
    /// A database with the same address is here already.
    known: bool,
}

impl Row {
    fn can_come(&self) -> bool {
        self.old.target.is_some() && self.environment.is_some()
    }
}

/// Look for old connections, and show them if there are any.
pub fn open(window: &mut Window, cx: &mut App) {
    let paths = cx.paths();
    let finding = cx.work(async move { import::find(&paths).await });
    window
        .spawn(cx, async move |cx| {
            let found = finding.await;
            cx.update(|window, cx| match found {
                Err(error) => show_error(&error, window, cx),
                Ok(found) if found.is_empty() => {
                    let text = cx.say(
                        "이 컴퓨터에 이전 버전의 연결이 없습니다.",
                        "There are no connections of an earlier version on this computer.",
                    );
                    window.push_notification(Notification::info(text), cx);
                }
                Ok(found) => Bring::open(found, window, cx),
            })
            .ok();
        })
        .detach();
}

impl Bring {
    pub fn open(found: Vec<Old>, window: &mut Window, cx: &mut App) {
        let elsewhere = cx.say("가져온 DB", "Imported");
        let rows = found.into_iter().map(|old| {
            let known = old.target.as_ref().is_some_and(|target| {
                cx.library().databases.iter().any(|database| {
                    database.engine() == target.engine()
                        && database.target.address() == target.address()
                })
            });
            let row = Row {
                project: old.project.clone().unwrap_or_else(|| elsewhere.to_owned()),
                environment: old.environment,
                chosen: false,
                known,
                old,
            };
            Row {
                chosen: row.can_come() && !known,
                ..row
            }
        });
        let bring = Self {
            rows: rows.collect(),
            busy: false,
            error: None,
        };
        let bring = cx.new(|_| bring);
        let title = cx.say("이전 버전에서 가져오기", "Bring over earlier connections");
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(title)
                .w(px(820.))
                .on_ok(no_enter)
                .child(bring.clone())
        });
    }

    fn chosen(&self) -> usize {
        self.rows.iter().filter(|row| row.chosen).count()
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen: Vec<_> = self
            .rows
            .iter()
            .filter(|row| row.chosen)
            .filter_map(|row| Some((row.old.clone(), row.project.clone(), row.environment?)))
            .collect();
        let count = chosen.len();
        let incomplete = chosen.iter().any(|(old, ..)| old.needs_password());
        self.busy = true;
        self.error = None;
        cx.notify();
        let core = cx.core();
        let bringing = cx.work(async move {
            for (old, project, environment) in chosen {
                core.bring(&old, &project, environment).await?;
            }
            Ok::<_, Error>(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = bringing.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                cx.notify();
                if let Err(error) = result {
                    this.error = Some(error);
                    return;
                }
                window.close_dialog(cx);
                let text = if incomplete {
                    cx.say(
                        "사용자 이름이나 비밀번호가 비어 있는 DB는 연결 설정에서 채우면 열립니다.",
                        "Databases without a user name or password open once you fill them in under connection settings.",
                    )
                } else {
                    cx.say("바로 열 수 있습니다.", "They are ready to open.")
                };
                let title = cx.say(
                    format!("DB {count}개를 가져왔습니다"),
                    format!("{count} databases added"),
                );
                window.push_notification(Notification::success(text).title(title), cx);
                go(Go::Page(Page::Projects), window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn row(
        &self,
        index: usize,
        projects: &[SharedString],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let row = &self.rows[index];
        let muted = cx.theme().muted_foreground;
        let supported = row.old.target.is_some();
        let state = if !supported {
            cx.say("지원하지 않는 DB", "Not supported")
        } else if row.known {
            cx.say("이미 있음", "Already here")
        } else if row.old.needs_user() {
            cx.say("사용자·비밀번호 필요", "Needs user and password")
        } else if row.old.needs_password() {
            cx.say("비밀번호 필요", "Needs a password")
        } else {
            ""
        };
        let page = cx.entity();
        let project = choice_in(
            Button::new(("bring-project", index))
                .small()
                .disabled(!supported),
            projects
                .iter()
                .map(|name| (name.to_string(), name.clone()))
                .collect(),
            Some(&row.project),
            "",
            {
                let page = page.clone();
                move |name: &String, _, cx| {
                    page.update(cx, |this, cx| {
                        this.rows[index].project.clone_from(name);
                        cx.notify();
                    });
                }
            },
        );
        let environments = Environment::ALL
            .map(|environment| (environment, environment.name(cx.lang()).into()))
            .to_vec();
        let environment = choice_in(
            Button::new(("bring-environment", index))
                .small()
                .disabled(!supported),
            environments,
            row.environment.as_ref(),
            cx.say("환경 고르기", "Choose"),
            move |environment, _, cx| {
                page.update(cx, |this, cx| {
                    let row = &mut this.rows[index];
                    // Naming the environment is what an old connection waited for.
                    row.chosen |= row.environment.is_none();
                    row.environment = Some(*environment);
                    cx.notify();
                });
            },
        );
        let name = match &row.old.target {
            Some(target) => div().child(engine_mark(target.engine(), cx)),
            None => div()
                .text_color(muted)
                .text_xs()
                .child(row.old.engine.clone()),
        };
        vec![
            Checkbox::new(("bring", index))
                .accessibility_label(row.old.name.clone())
                .checked(row.chosen)
                .disabled(!row.can_come())
                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                    this.rows[index].chosen = *on;
                    cx.notify();
                }))
                .into_any_element(),
            name.into_any_element(),
            div()
                .truncate()
                .child(row.old.name.clone())
                .into_any_element(),
            project.into_any_element(),
            environment.into_any_element(),
            div().text_color(muted).child(state).into_any_element(),
        ]
    }
}

impl Render for Bring {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut projects: Vec<SharedString> = cx
            .library()
            .projects
            .iter()
            .map(|project| project.name.clone().into())
            .collect();
        for row in &self.rows {
            let known = |name: &SharedString| name.to_lowercase() == row.project.to_lowercase();
            if !projects.iter().any(known) {
                projects.push(row.project.clone().into());
            }
        }
        let rows: Vec<_> = (0..self.rows.len())
            .map(|index| self.row(index, &projects, cx))
            .collect();
        let chosen = self.chosen();
        v_flex()
            .gap_4()
            .child(note(
                cx.say(
                    "이전 앱의 데이터는 읽기만 하고 그대로 둡니다. 비밀번호를 옮길 때 시스템이 키체인 접근을 물을 수 있습니다.",
                    "The earlier app's data is only read and stays as it is. The system may ask before a password is taken from the keychain.",
                ),
                cx,
            ))
            .child(
                div()
                    .id("bring-rows")
                    .max_h(rems(26.))
                    .child(listing(
                        &[
                            ("", Some(rems(2.))),
                            ("", Some(rems(4.5))),
                            (cx.say("이름", "Name"), None),
                            (cx.say("프로젝트", "Project"), Some(rems(12.))),
                            (cx.say("환경", "Environment"), Some(rems(8.5))),
                            ("", Some(rems(11.))),
                        ],
                        rows,
                        cx,
                    ))
                    .overflow_y_scrollbar(),
            )
            .children(self.error.as_ref().map(|error| error_box(error, cx)))
            .child(
                dialog_buttons(cx).child(
                    Button::new("bring-now")
                        .primary()
                        .label(cx.say(format!("{chosen}개 가져오기"), format!("Bring {chosen}")))
                        .disabled(chosen == 0)
                        .loading(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
                ),
            )
    }
}
