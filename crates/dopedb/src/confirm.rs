//! What a person sees before SQL changes something: which database, which SQL, which
//! tables, and how many rows that touches right now.

use std::cell::Cell;
use std::rc::Rc;

use dopedb_core::app::{Agreed, Draft};
use dopedb_core::model::Environment;
use dopedb_core::safety::policy::Confirm;
use dopedb_core::safety::{Effect, Statement};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, RenderOnce, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, point,
    px, rems,
};

use crate::forms::{dialog_buttons, labeled, no_enter, on_enter};
use crate::look::{self, Reachable as _, code_block, environment_tag, icon};
use crate::services::Desk as _;

type Agree = Box<dyn FnOnce(Agreed, &mut Window, &mut App)>;

pub struct ConfirmRun {
    draft: Draft,
    /// Counted while the person reads.
    matches: Option<Vec<Option<u64>>>,
    name: Entity<InputState>,
    agree: Option<Agree>,
    _typed: Subscription,
}

impl ConfirmRun {
    /// Ask the person, and go on with their answer. Closing the dialog runs nothing.
    pub fn open(
        draft: Draft,
        window: &mut Window,
        cx: &mut App,
        agree: impl FnOnce(Agreed, &mut Window, &mut App) + 'static,
    ) {
        let environment = draft.database.environment;
        let name = environment.name(cx.lang());
        let title = cx.say(
            format!("{name} DB에서 실행할까요?"),
            format!("Run this on {name}?"),
        );
        let typed = draft.plan.confirm == Confirm::TypeName;
        let confirm = cx.new(|cx| Self::new(draft, Box::new(agree), window, cx));
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) && typed {
                let input = confirm.read(cx).name.clone();
                input.focus_handle(cx).focus(window, cx);
            }
            dialog
                .title(title.clone())
                .w(px(560.))
                .overlay_closable(false)
                .on_ok(on_enter(&confirm, Self::name_typed))
                .child(confirm.clone())
        });
    }

    fn new(draft: Draft, agree: Agree, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(&draft.database.name));
        let core = cx.core();
        let (database, statements) = (draft.database.clone(), draft.statements.clone());
        let counting = cx.work(async move { core.count_matches(&database, &statements).await });
        cx.spawn(async move |this, cx| {
            let matches = counting.await;
            this.update(cx, |this, cx| {
                this.matches = Some(matches);
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self {
            _typed: cx.subscribe(&name, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            draft,
            matches: None,
            name,
            agree: Some(agree),
        }
    }

    fn agreed(&self, cx: &App) -> Option<Agreed> {
        match self.draft.plan.confirm {
            Confirm::None => Some(Agreed::Unasked),
            Confirm::Button => Some(Agreed::Button),
            Confirm::TypeName => {
                let typed = self.name.read(cx).value().trim().to_owned();
                (typed == self.draft.database.name).then_some(Agreed::Typed(typed))
            }
        }
    }

    /// Enter ends typing the name. Where a button is enough, it has to be pressed.
    fn name_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.plan.confirm == Confirm::TypeName {
            self.run(window, cx);
        }
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(agreed) = self.agreed(cx) else {
            return;
        };
        if let Some(agree) = self.agree.take() {
            window.close_dialog(cx);
            // The screen behind the dialog goes on once this one is done.
            window.defer(cx, move |window, cx| agree(agreed, window, cx));
        }
    }
}

impl Render for ConfirmRun {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let database = &self.draft.database;
        let production = database.environment == Environment::Production;
        let ready = self.agreed(cx).is_some();
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(environment_tag(database.environment, cx))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.draft.project.clone()),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(database.name.clone()),
                    ),
            )
            .child(changes(&self.draft.statements, self.matches.as_deref(), cx))
            .when(self.draft.plan.confirm == Confirm::TypeName, |this| {
                let name = &database.name;
                this.child(labeled(
                    cx.say(
                        format!("계속하려면 DB 이름 ‘{name}’을 입력하세요"),
                        format!("Type the database name “{name}” to go on"),
                    ),
                    Input::new(&self.name),
                ))
            })
            .child(
                dialog_buttons(cx).child(
                    Button::new("run-now")
                        .map(|this| {
                            if production {
                                this.danger()
                            } else {
                                this.primary()
                            }
                        })
                        .label(cx.say("실행", "Run"))
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
                ),
            )
    }
}

/// The SQL and what it does, for the person who decides about it.
pub fn changes(statements: &[Statement], matches: Option<&[Option<u64>]>, cx: &App) -> Div {
    let sql: Vec<&str> = statements
        .iter()
        .map(|statement| statement.sql.trim())
        .collect();
    let mut effects = v_flex().gap_1().text_sm();
    for (index, statement) in statements.iter().enumerate() {
        if statement.effect().is_read() {
            continue;
        }
        effects = effects.child(effect_line(
            statement,
            matches.map(|matches| matches.get(index).copied().flatten()),
            cx,
        ));
    }
    v_flex()
        .gap_3()
        .child(Script(sql.join(";\n\n").into()))
        .child(effects)
}

/// The SQL of a decision. Its scroll bar always shows, so nobody misses that it goes on.
#[derive(IntoElement)]
struct Script(SharedString);

impl RenderOnce for Script {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = window.use_keyed_state("script-scroll", cx, |_, _| ScrollHandle::default());
        let scroll = scroll.read(cx).clone();
        // Known once it has been drawn, so a dialog still opens on its first button.
        let goes_on = scroll.max_offset().y > px(0.);
        div()
            .relative()
            .child(
                code_block(self.0, cx)
                    .id("script")
                    .max_h(rems(18.))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .when(goes_on, |this| {
                        let scroll = scroll.clone();
                        this.reachable(cx).on_key_down(move |event, window, _| {
                            let page = scroll.bounds().size.height;
                            let down = match event.keystroke.key.as_str() {
                                "up" => -page / 8.,
                                "down" => page / 8.,
                                "pageup" => -page,
                                "pagedown" => page,
                                _ => return,
                            };
                            let y = scroll.offset().y - down;
                            let y = y.clamp(-scroll.max_offset().y, px(0.));
                            scroll.set_offset(point(px(0.), y));
                            window.refresh();
                        })
                    }),
            )
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&scroll)
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout(),
                ),
            )
    }
}

/// One line for one statement. `matching` is `None` while the rows are being counted.
fn effect_line(statement: &Statement, matching: Option<Option<u64>>, cx: &App) -> Div {
    let theme = cx.theme();
    let tables = statement.analysis.targets.join(", ");
    let (what, warn) = match (statement.effect(), statement.verb.as_str()) {
        (Effect::Change { every_row: true }, "DELETE") => (
            cx.say(
                "WHERE가 없어 모든 행이 지워질 수 있습니다",
                "No WHERE, so this can delete every row",
            ),
            true,
        ),
        (Effect::Change { every_row: true }, _) => (
            cx.say(
                "WHERE가 없어 모든 행이 바뀔 수 있습니다",
                "No WHERE, so this can change every row",
            ),
            true,
        ),
        (Effect::Change { .. }, "DELETE") => (cx.say("행 삭제", "Deletes rows"), false),
        (Effect::Change { .. }, "INSERT") => (cx.say("행 추가", "Adds rows"), false),
        (Effect::Change { .. }, _) => (cx.say("데이터 변경", "Changes data"), false),
        (Effect::Schema, "DROP") => (cx.say("통째로 지워집니다", "Removes it completely"), true),
        (Effect::Schema, "TRUNCATE") => (cx.say("모든 행이 지워집니다", "Deletes every row"), true),
        (
            Effect::Schema,
            "ANALYZE" | "CLUSTER" | "OPTIMIZE" | "REFRESH" | "REINDEX" | "REPACK" | "REPAIR"
            | "VACUUM",
        ) => (cx.say("유지 관리 작업", "Maintenance"), false),
        (Effect::Schema, _) => (cx.say("구조 변경", "Changes the structure"), false),
        (Effect::Privilege, _) => (
            cx.say(
                "사용자·역할·소유자·권한 변경",
                "Changes users, roles, owners or permissions",
            ),
            true,
        ),
        (Effect::Server, _) => (
            cx.say(
                "서버 자체나 DB 밖에 영향을 주고, 되돌릴 수 없습니다",
                "Acts on the server or outside the database, and cannot be undone",
            ),
            true,
        ),
        (Effect::Session, _) => (cx.say("세션 설정", "Session setting"), false),
        _ => (
            cx.say(
                "무엇을 바꾸는지 미리 알 수 없습니다",
                "What it changes cannot be told in advance",
            ),
            true,
        ),
    };
    let rows = match matching {
        Some(Some(number)) => {
            let rows = look::rows(number, cx);
            Some(cx.say(
                format!("지금 {rows}이 해당합니다"),
                format!("Matches {rows} right now"),
            ))
        }
        None if statement.analysis.count_sql.is_some() => {
            Some(cx.say("해당 행 세는 중…", "Counting rows…").to_owned())
        }
        _ => None,
    };
    h_flex()
        .items_start()
        .gap_2()
        .child(
            icon(if warn {
                IconName::TriangleAlert
            } else {
                IconName::Pencil
            })
            .mt_0p5()
            .flex_none()
            .text_color(if warn {
                theme.red
            } else {
                theme.muted_foreground
            }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_x_2()
                        .when(!tables.is_empty(), |this| {
                            this.child(
                                div()
                                    .font_family(theme.mono_font_family.clone())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tables),
                            )
                        })
                        .child(
                            div()
                                .when(warn, |this| this.text_color(theme.red))
                                .child(what),
                        ),
                )
                .children(rows.map(|rows| div().text_color(theme.muted_foreground).child(rows))),
        )
}

/// Ask before writes to a guarded database are allowed at all.
pub fn unlock(database: &dopedb_core::model::Database, window: &mut Window, cx: &mut App) {
    let id = database.id;
    let environment = database.environment.name(cx.lang());
    let title = cx.say(
        format!("{environment} ‘{}’의 쓰기 잠금을 풀까요?", database.name),
        format!("Unlock writes to {environment} “{}”?", database.name),
    );
    let text = cx.say(
        "다시 잠글 때까지 이 DB를 바꾸는 SQL을 실행할 수 있습니다. 바꾸는 SQL은 실행할 때마다 확인하고, AI의 쓰기도 매번 승인을 받습니다.",
        "Until you lock it again, SQL that changes this database can run. Every change still asks first, and AI tools need your approval each time.",
    );
    let open = Rc::new(move |cx: &mut App| {
        let core = cx.core();
        cx.work(async move { core.set_writes_locked(id, false).await })
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let open = Rc::clone(&open);
        dialog
            .title(title.clone())
            .w(px(440.))
            .on_ok(no_enter)
            .child(
                v_flex().gap_4().child(look::note(text, cx)).child(
                    dialog_buttons(cx).child(
                        Button::new("unlock")
                            .primary()
                            .label(cx.say("잠금 풀기", "Unlock writes"))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                crate::forms::report(open(cx), window, cx);
                            }),
                    ),
                ),
            )
    });
}
