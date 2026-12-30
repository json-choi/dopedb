//! What ran on which database, and who ran it: the person or one of their AI tools.

use std::ops::Range;

use dopedb_core::ai::Place;
use dopedb_core::app::Event;
use dopedb_core::error::Error;
use dopedb_core::model::DatabaseId;
use dopedb_core::store::{Activity, ActivityFilter, Outcome};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, rems, uniform_list,
};

use crate::forms::{choice, segment, segments};
use crate::look::{
    Reachable as _, code_block, duration, empty, environment_tag, error_box, folder, moment,
    page_title, rows, watch_room,
};
use crate::services::Desk as _;
use crate::shell::{Go, go};

/// Entries read at a time.
const PART: u32 = 300;

/// Widths of the columns before and after the SQL.
const WHEN: Rems = rems(8.);
const WHO: Rems = rems(8.);
const WHERE: Rems = rems(16.);
const RESULT: Rems = rems(9.);

pub struct ActivityPage {
    filter: ActivityFilter,
    limit: u32,
    entries: Vec<Activity>,
    error: Option<Error>,
    selected: Option<i64>,
    /// There is only room for when, where and the SQL.
    narrow: bool,
    _news: Subscription,
}

impl ActivityPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let news = cx.news();
        let page = Self {
            filter: ActivityFilter::default(),
            limit: PART,
            entries: Vec::new(),
            error: None,
            selected: None,
            narrow: false,
            _news: cx.subscribe(&news, |this, _, event, cx| {
                if matches!(event, Event::Activity | Event::Library) {
                    this.read(cx);
                }
            }),
        };
        page.read(cx);
        page
    }

    /// Show what happened in one database, or in all.
    pub fn show(&mut self, database: Option<DatabaseId>, cx: &mut Context<Self>) {
        self.filter = ActivityFilter {
            database,
            ..ActivityFilter::default()
        };
        self.look(cx);
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.limit = PART;
        self.selected = None;
        self.read(cx);
    }

    fn read(&self, cx: &mut Context<Self>) {
        let (core, filter, limit) = (cx.core(), self.filter, self.limit);
        let reading = cx.work(async move { core.store().activity(filter, limit).await });
        cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                // Somebody may have changed the filter in the meantime.
                if (this.filter, this.limit) != (filter, limit) {
                    return;
                }
                match read {
                    Ok(entries) => {
                        this.entries = entries;
                        this.error = None;
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut who = segments(cx).w(rems(15.));
        for (by_ai, name) in [
            (None, cx.say("모두", "Everyone")),
            (Some(false), cx.say("나", "Me")),
            (Some(true), "AI"),
        ] {
            let id = ("who", by_ai.map_or(0, |by_ai| 1 + usize::from(by_ai)));
            who = who.child(segment(id, self.filter.by_ai == by_ai, name, cx).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.filter.by_ai = by_ai;
                    this.look(cx);
                }),
            ));
        }
        let library = cx.library();
        let mut databases = vec![(None, SharedString::from(cx.say("모든 DB", "All databases")))];
        for project in &library.projects {
            for database in library
                .databases
                .iter()
                .filter(|d| d.project_id == project.id)
            {
                let environment = database.environment.short_name(cx.lang());
                let name = format!("{} · {environment} · {}", project.name, database.name);
                databases.push((Some(database.id), name.into()));
            }
        }
        let page = cx.entity();
        h_flex()
            .justify_between()
            .gap_4()
            .p_4()
            .pl_6()
            .child(page_title(cx.say("기록", "Activity")))
            .child(h_flex().gap_3().child(who).child(choice(
                "activity-database",
                databases,
                Some(&self.filter.database),
                cx.say("지운 DB", "Removed database"),
                move |database, _, cx| {
                    page.update(cx, |this, cx| {
                        this.filter.database = *database;
                        this.look(cx);
                    });
                },
            )))
    }

    fn head(&self, cx: &App) -> Div {
        let name = |width: Option<Rems>, name: &'static str| {
            div()
                .min_w_0()
                .px_2()
                .map(|this| match width {
                    Some(width) => this.w(width).flex_none(),
                    None => this.flex_1(),
                })
                .child(name)
        };
        h_flex()
            .h_7()
            .flex_none()
            .px_4()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().muted_foreground)
            .child(name(Some(WHEN), cx.say("언제", "When")))
            .when(!self.narrow, |this| {
                this.child(name(Some(WHO), cx.say("누가", "Who")))
            })
            .child(name(Some(WHERE), cx.say("어디서", "Where")))
            .child(name(None, "SQL"))
            .when(!self.narrow, |this| {
                this.child(name(Some(RESULT), cx.say("결과", "Result")))
            })
    }

    fn rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        range.map(|index| self.row(index, cx)).collect()
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(entry) = self.entries.get(index) else {
            return div()
                .px_4()
                .child(
                    Button::new("older")
                        .ghost()
                        .small()
                        .label(cx.say("이전 기록 더 보기", "Show older ones"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.limit += PART;
                            this.read(cx);
                        })),
                )
                .into_any_element();
        };
        let theme = cx.theme();
        let (id, selected) = (entry.id, self.selected == Some(entry.id));
        let cell = |width: Rems| div().w(width).flex_none().min_w_0().px_2().truncate();
        let muted = theme.muted_foreground;
        let sql = entry
            .sql
            .split_whitespace()
            .take(40)
            .collect::<Vec<_>>()
            .join(" ");
        let (result, color) = result(entry, cx);
        h_flex()
            .id(("activity", id as u64))
            .role(Role::ListItem)
            .aria_label(sql.clone())
            .aria_selected(selected)
            .reachable(cx)
            .test_support()
            .w_full()
            .h(rems(1.85))
            .px_4()
            .text_sm()
            .map(|this| {
                if selected {
                    this.bg(theme.secondary_active)
                } else {
                    this.hover(|this| this.bg(theme.accent))
                }
            })
            .child(cell(WHEN).text_color(muted).child(moment(entry.at, cx)))
            .when(!self.narrow, |this| {
                this.child(cell(WHO).child(who(entry, cx)))
            })
            .child(
                cell(WHERE).child(
                    h_flex()
                        .gap_2()
                        .child(environment_tag(entry.environment, cx))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(format!("{} · {}", entry.project, entry.database)),
                        ),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .truncate()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(theme.mono_font_size)
                    .child(sql),
            )
            .when(!self.narrow, |this| {
                this.child(cell(RESULT).text_color(color).child(result))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = (this.selected != Some(id)).then_some(id);
                cx.notify();
            }))
            .into_any_element()
    }

    fn detail(&self, entry: &Activity, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let (result, color) = result(entry, cx);
        let by = match &entry.folder {
            Some(path) if !path.is_empty() => format!("{} · {}", who(entry, cx), folder(path)),
            _ => who(entry, cx),
        };
        let database = cx
            .library()
            .database(entry.database_id)
            .map(|known| known.id);
        let sql = entry.sql.clone();
        v_flex()
            .size_full()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .flex_none()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2()
                            .text_sm()
                            .child(environment_tag(entry.environment, cx))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{} · {}", entry.project, entry.database)),
                            ),
                    )
                    .child(
                        Button::new("close-detail")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip(cx.say("닫기", "Close"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selected = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("activity-detail")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .p_3()
                            .gap_3()
                            .text_sm()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(div().text_color(color).child(result))
                                    .child(div().text_color(muted).child(by))
                                    .child(div().text_color(muted).child(moment(entry.at, cx))),
                            )
                            .children(entry.message.as_ref().map(|message| {
                                let about = match entry.client {
                                    Some(_) => cx.say("AI가 받은 답", "What the AI was told"),
                                    None => cx.say("메시지", "Message"),
                                };
                                v_flex()
                                    .gap_1()
                                    .child(div().text_color(muted).child(about))
                                    .child(code_block(message.get(cx.lang()).to_owned(), cx))
                            }))
                            .child(code_block(entry.sql.clone(), cx))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .children(database.map(|database| {
                                        Button::new("open-again")
                                            .outline()
                                            .small()
                                            .icon(IconName::FileCode)
                                            .label(cx.say("SQL 탭으로 열기", "Open in a SQL tab"))
                                            .on_click(move |_, window, cx| {
                                                let sql = sql.clone();
                                                let title = String::new();
                                                go(
                                                    Go::Sql {
                                                        database,
                                                        title,
                                                        sql,
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            })
                                    }))
                                    .child(
                                        Clipboard::new("copy-activity")
                                            .value(entry.sql.clone())
                                            .tooltip(cx.say("SQL 복사", "Copy the SQL")),
                                    ),
                            ),
                    ),
            )
    }
}

fn who(entry: &Activity, cx: &App) -> String {
    match &entry.client {
        Some(client) => Place::name_of(client).to_owned(),
        None => cx.say("나", "Me").to_owned(),
    }
}

/// What came of it, in a word or a number.
fn result(entry: &Activity, cx: &App) -> (String, gpui_kit::Hsla) {
    let theme = cx.theme();
    let word = |word: &str| word.to_owned();
    match entry.outcome {
        Outcome::Done => {
            let rows = entry.rows.map(|number| rows(number, cx));
            let time = entry.duration.map(|time| duration(time, cx));
            let parts: Vec<_> = rows.into_iter().chain(time).collect();
            let text = if parts.is_empty() {
                word(cx.say("완료", "Done"))
            } else {
                parts.join(" · ")
            };
            (text, theme.foreground)
        }
        Outcome::Failed => (word(cx.say("실패", "Failed")), theme.red),
        Outcome::Refused => (
            word(cx.say("실행 안 함", "Not run")),
            theme.muted_foreground,
        ),
        Outcome::Cancelled => (word(cx.say("중지함", "Stopped")), theme.muted_foreground),
        Outcome::Unknown => (word(cx.say("결과 모름", "Outcome unknown")), theme.red),
    }
}

impl Render for ActivityPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = v_flex().size_full().child(self.toolbar(cx)).children(
            self.error
                .as_ref()
                .map(|error| div().px_6().child(error_box(error, cx))),
        );
        if self.entries.is_empty() {
            return page.child(empty(
                IconName::RotateCcwClock,
                cx.say("아직 기록이 없습니다", "Nothing here yet"),
                cx.say(
                    "직접 실행한 SQL과 AI가 실행하거나 요청한 SQL이 모두 여기에 남습니다. 이 컴퓨터에만 저장됩니다.",
                    "The SQL you run and everything your AI tools run or ask for is listed here. It stays on this computer.",
                ),
                cx,
            ));
        }
        let more = usize::from(self.entries.len() >= self.limit as usize);
        let list = uniform_list(
            "activity",
            self.entries.len() + more,
            cx.processor(Self::rows),
        )
        .flex_1()
        .min_h_0();
        let selected = self
            .selected
            .and_then(|id| self.entries.iter().find(|entry| entry.id == id));
        let detail = selected.map(|entry| self.detail(entry, cx));
        page.child(
            div()
                .flex_1()
                .min_h_0()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    h_resizable("activity-split")
                        .child(
                            resizable_panel().child(
                                v_flex()
                                    .relative()
                                    .size_full()
                                    .child(watch_room(800., cx.weak_entity(), |this| {
                                        &mut this.narrow
                                    }))
                                    .child(self.head(cx))
                                    .child(list),
                            ),
                        )
                        .children(detail.map(|detail| {
                            resizable_panel()
                                .size(px(380.))
                                .size_range(px(260.)..px(720.))
                                .fixed()
                                .child(detail)
                        })),
                ),
        )
    }
}
