//! One tab that shows a table: its rows page by page, or how it is built.

use std::sync::Arc;
use std::time::Duration;

use dopedb_core::app::Event;
use dopedb_core::browse::{Filter, PAGE, Test, View};
use dopedb_core::catalog::{Definition, ForeignKey, TableDetail, TableName};
use dopedb_core::error::Error;
use dopedb_core::exec::ResultSet;
use dopedb_core::model::{Database, DatabaseId};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Rems, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use tokio_util::sync::CancellationToken;

use crate::database_form::DatabaseForm;
use crate::export::export_csv;
use crate::forms::{choice, segment, segments};
use crate::grid::{FromTable, Grid, GridEvent};
use crate::look::{
    code_block, count, duration, environment_tag, error_box, icon, listing, rows, section_title,
    watch_room, words_or_tip,
};
use crate::services::Desk as _;
use crate::shell::{Go, Refresh, go};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Showing {
    Rows,
    Structure,
}

pub struct TableTab {
    pub database: DatabaseId,
    pub table: TableName,
    /// Nothing was done with it yet, so the next table may take its place.
    pub passing: bool,
    showing: Showing,
    view: View,
    detail: Option<Arc<TableDetail>>,
    grid: Option<(Entity<Grid>, Subscription)>,
    page: Option<Loaded>,
    loading: Option<CancellationToken>,
    error: Option<Error>,
    adding: Option<NewFilter>,
    /// There is no room for the words on the buttons.
    narrow: bool,
    _news: Subscription,
}

struct Loaded {
    rows: usize,
    more: bool,
    duration: Duration,
}

/// A condition that is being put together.
struct NewFilter {
    column: Option<String>,
    test: Test,
    value: Entity<InputState>,
    _typed: Subscription,
}

impl TableTab {
    pub fn new(
        database: DatabaseId,
        table: TableName,
        view: View,
        showing: Showing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let news = cx.news();
        let mut this = Self {
            passing: view == View::default() && showing == Showing::Rows,
            _news: cx.subscribe_in(&news, window, |this, _, event, window, cx| {
                if *event == Event::Catalog(this.database) {
                    this.read_detail(window, cx);
                }
            }),
            database,
            table,
            showing,
            view,
            detail: None,
            grid: None,
            page: None,
            loading: None,
            error: None,
            adding: None,
            narrow: false,
        };
        this.load(window, cx);
        this
    }

    fn database(&self, cx: &App) -> Option<Database> {
        cx.library().database(self.database).cloned()
    }

    /// Read how the table is built again, after somebody changed it.
    fn read_detail(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(database) = self.database(cx) else {
            return;
        };
        let (core, table) = (cx.core(), self.table.clone());
        let reading = cx.work(async move { core.table(&database, &table).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(detail) = reading.await {
                this.update(cx, |this, cx| {
                    this.detail = Some(detail);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Read the page the view asks for. A newer request takes over from an older one.
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(database) = self.database(cx) else {
            return;
        };
        if let Some(old) = self.loading.take() {
            old.cancel();
        }
        let stop = CancellationToken::new();
        self.loading = Some(stop.clone());
        cx.notify();
        let (core, table, view) = (cx.core(), self.table.clone(), self.view.clone());
        let halt = stop.clone();
        let reading = cx.work(async move {
            let detail = core.table(&database, &table).await?;
            let rows = core.page(&database, &table, &view, &halt).await?;
            Ok::<_, Error>((detail, rows))
        });
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await;
            this.update_in(cx, |this, window, cx| {
                if stop.is_cancelled() {
                    return;
                }
                this.loading = None;
                match read {
                    Ok((detail, rows)) => {
                        this.error = None;
                        this.detail = Some(detail);
                        this.show(rows, window, cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show(&mut self, rows: ResultSet, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Some(Loaded {
            rows: rows.rows.len(),
            more: rows.truncated,
            duration: rows.duration,
        });
        let detail = self.detail.as_deref();
        let from_table = FromTable {
            key: detail
                .map(|detail| {
                    detail
                        .primary_key()
                        .into_iter()
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            links: detail
                .map(|detail| detail.foreign_keys.clone())
                .unwrap_or_default(),
            sort: self.view.sort.clone(),
            skipped: self.view.page * PAGE,
        };
        match &self.grid {
            Some((grid, _)) => grid.update(cx, |grid, cx| grid.show(rows, Some(from_table), cx)),
            None => {
                let grid = cx.new(|cx| Grid::new(rows, Some(from_table), window, cx));
                let events = cx.subscribe_in(&grid, window, Self::on_grid);
                self.grid = Some((grid, events));
            }
        }
    }

    fn on_grid(
        &mut self,
        _: &Entity<Grid>,
        event: &GridEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GridEvent::Sort(sort) => self.look(window, cx, |view| view.sort = sort.clone()),
            GridEvent::Filter(filter) => self.filter(filter.clone(), window, cx),
            GridEvent::Follow(link, values) => {
                let filters = link
                    .other_columns
                    .iter()
                    .zip(values)
                    .map(|(column, value)| Filter {
                        column: column.clone(),
                        test: Test::Is,
                        value: value.text().unwrap_or_default().into_owned(),
                    });
                let view = View {
                    filters: filters.collect(),
                    ..View::default()
                };
                go(
                    Go::Table {
                        database: self.database,
                        table: link.other_table.clone(),
                        view,
                        showing: Showing::Rows,
                    },
                    window,
                    cx,
                );
            }
        }
    }

    /// Change what is shown. Everything but turning the page starts at the first one.
    fn look(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut View),
    ) {
        self.passing = false;
        self.view.page = 0;
        change(&mut self.view);
        self.load(window, cx);
    }

    fn filter(&mut self, filter: Filter, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.filters.contains(&filter) {
            return;
        }
        self.look(window, cx, |view| view.filters.push(filter));
    }

    pub fn showing(&self) -> Showing {
        self.showing
    }

    pub fn show_as(&mut self, showing: Showing, cx: &mut Context<Self>) {
        self.showing = showing;
        self.passing = false;
        cx.notify();
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(stop) = self.loading.take() {
            stop.cancel();
            cx.notify();
        }
    }

    /// What the bar at the bottom says about this tab.
    pub fn status(&self, cx: &App) -> Option<SharedString> {
        let page = self.page.as_ref()?;
        let time = duration(page.duration, cx);
        Some(format!("{} · {time}", rows(page.rows as u64, cx)).into())
    }

    fn start_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = cx.new(|cx| InputState::new(window, cx).placeholder(cx.say("값", "Value")));
        value.focus_handle(cx).focus(window, cx);
        self.adding = Some(NewFilter {
            column: None,
            test: Test::Is,
            _typed: cx.subscribe_in(&value, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add_filter(window, cx);
                }
            }),
            value,
        });
        cx.notify();
    }

    fn add_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(NewFilter {
            column: Some(column),
            test,
            value,
            ..
        }) = &self.adding
        else {
            return;
        };
        let filter = Filter {
            column: column.clone(),
            test: *test,
            value: value.read(cx).value().to_string(),
        };
        self.adding = None;
        self.filter(filter, window, cx);
        cx.notify();
    }

    // ---- Drawing -----------------------------------------------------------

    fn toolbar(&self, database: &Database, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows_shown = self.showing == Showing::Rows;
        let tab = |showing: Showing, name: &'static str, cx: &mut Context<Self>| {
            segment(
                ("showing", showing as usize),
                self.showing == showing,
                name,
                cx,
            )
            .px_3()
            .on_click(cx.listener(move |this, _, _, cx| this.show_as(showing, cx)))
        };
        let others: Vec<Database> = cx
            .library()
            .databases
            .iter()
            .filter(|other| {
                other.project_id == database.project_id && other.environment != database.environment
            })
            .cloned()
            .collect();
        let elsewhere = {
            let (table, view, showing) = (self.table.clone(), self.view.clone(), self.showing);
            let words = cx.say("다른 환경에서 보기", "Show elsewhere");
            Button::new("elsewhere")
                .ghost()
                .small()
                .icon(IconName::Layers)
                .map(|this| words_or_tip(this, words, self.narrow))
                .dropdown_caret(!self.narrow)
                .disabled(others.is_empty())
                .dropdown_menu(move |mut menu, _, cx| {
                    for other in &others {
                        let to = Go::Table {
                            database: other.id,
                            table: table.clone(),
                            view: View {
                                page: 0,
                                ..view.clone()
                            },
                            showing,
                        };
                        let place = other.environment.name(cx.lang());
                        menu = menu.item(
                            PopupMenuItem::new(format!("{place} · {}", other.name))
                                .on_click(move |_, window, cx| go(to.clone(), window, cx)),
                        );
                    }
                    menu
                })
        };
        h_flex()
            .relative()
            .flex_none()
            .h_10()
            .px_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(watch_room(840., cx.weak_entity(), |this| &mut this.narrow))
            .child(
                segments(cx)
                    .flex_none()
                    .child(tab(Showing::Rows, cx.say("데이터", "Data"), cx))
                    .child(tab(Showing::Structure, cx.say("구조", "Structure"), cx)),
            )
            .child(environment_tag(database.environment, cx))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .child(format!("{} / {}", database.name, self.table)),
            )
            .child(div().flex_1())
            .when(rows_shown, |this| {
                this.child(self.pages(cx)).child(
                    Button::new("filter")
                        .ghost()
                        .small()
                        .icon(IconName::Funnel)
                        .label(cx.say("필터", "Filter"))
                        .selected(self.adding.is_some())
                        .disabled(self.detail.is_none())
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.adding.take().is_none() {
                                this.start_filter(window, cx);
                            }
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("as-sql")
                    .ghost()
                    .small()
                    .icon(IconName::FileCode)
                    .map(|this| {
                        words_or_tip(this, cx.say("SQL로 열기", "Open as SQL"), self.narrow)
                    })
                    .disabled(self.detail.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.open_as_sql(window, cx))),
            )
            .child(elsewhere)
            .when(rows_shown, |this| {
                this.child(
                    Button::new("save-csv")
                        .ghost()
                        .small()
                        .icon(IconName::Download)
                        .when(!self.narrow, |this| this.label("CSV"))
                        .tooltip(cx.say(
                            "조건에 맞는 모든 행을 CSV 파일로 저장",
                            "Save every matching row as CSV",
                        ))
                        .disabled(self.detail.is_none())
                        .on_click(cx.listener(|this, _, window, cx| this.save_csv(window, cx))),
                )
                .child(
                    Button::new("refresh")
                        .ghost()
                        .small()
                        .icon(IconName::RefreshCw)
                        .tooltip_with_action(cx.say("새로 고침", "Refresh"), &Refresh, None)
                        .loading(self.loading.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
                )
                .child(Grid::details_button(cx))
            })
    }

    /// Which rows these are, and the way to the ones before and after.
    fn pages(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = self.view.page;
        let (rows, more) = self
            .page
            .as_ref()
            .map_or((0, false), |page| (page.rows, page.more));
        let first = page * PAGE;
        let range = match rows {
            0 => "0".to_owned(),
            rows => format!(
                "{}–{}",
                count(first as u64 + 1),
                count((first + rows) as u64)
            ),
        };
        let total = self
            .detail
            .as_ref()
            .and_then(|detail| detail.rows)
            .filter(|total| self.view.filters.is_empty() && *total >= (first + rows) as u64);
        let text = match total {
            Some(total) if more => cx.say(
                format!("{range} / 약 {}", count(total)),
                format!("{range} of about {}", count(total)),
            ),
            _ if more => format!("{range}+"),
            _ => range,
        };
        let turn = |id: &'static str,
                    name: IconName,
                    tip: &'static str,
                    to: Option<usize>,
                    cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .small()
                .icon(name)
                .tooltip(tip)
                .disabled(to.is_none() || self.loading.is_some())
                .on_click(cx.listener(move |this, _, window, cx| {
                    let page = to.unwrap_or_default();
                    this.look(window, cx, |view| view.page = page);
                }))
        };
        let (back, on) = (
            cx.say("이전 페이지", "Previous page"),
            cx.say("다음 페이지", "Next page"),
        );
        h_flex()
            .flex_none()
            .gap_0p5()
            .child(turn(
                "back",
                IconName::ChevronLeft,
                back,
                page.checked_sub(1),
                cx,
            ))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_nowrap()
                    .child(text),
            )
            .child(turn(
                "on",
                IconName::ChevronRight,
                on,
                more.then_some(page + 1),
                cx,
            ))
    }

    fn query(&self, all: bool, cx: &App) -> Option<gpui_kit::Task<Result<String, Error>>> {
        let database = self.database(cx)?;
        let (core, table, mut view) = (cx.core(), self.table.clone(), self.view.clone());
        view.page = 0;
        Some(cx.work(async move { core.view_query(&database, &table, &view, all).await }))
    }

    fn open_as_sql(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(query) = self.query(false, cx) else {
            return;
        };
        let database = self.database;
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(sql) = query.await {
                let to = Go::Sql {
                    database,
                    title: String::new(),
                    sql,
                };
                cx.update(|window, cx| go(to, window, cx)).ok();
            }
        })
        .detach();
    }

    fn save_csv(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(query) = self.query(true, cx) else {
            return;
        };
        let (database, name) = (self.database, self.table.name.clone());
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(sql) = query.await {
                cx.update(|window, cx| export_csv(database, sql, &name, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// The conditions the rows have to meet, and the one being added.
    fn filters(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.view.filters.is_empty() && self.adding.is_none() {
            return None;
        }
        let mut bar = h_flex()
            .flex_none()
            .flex_wrap()
            .px_2()
            .py_1p5()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border);
        for (index, filter) in self.view.filters.iter().enumerate() {
            bar = bar.child(
                h_flex()
                    .h_7()
                    .pl_2()
                    .gap_1()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary)
                    .text_sm()
                    .child(
                        div()
                            .max_w(rems(24.))
                            .truncate()
                            .child(filter_text(filter, cx)),
                    )
                    .child(
                        Button::new(("drop-filter", index))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip(cx.say("조건 지우기", "Remove condition"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.look(window, cx, |view| {
                                    view.filters.remove(index);
                                });
                            })),
                    ),
            );
        }
        if let (Some(adding), Some(detail)) = (&self.adding, &self.detail) {
            let columns = detail
                .columns
                .iter()
                .map(|column| (column.name.clone(), column.name.clone().into()))
                .collect();
            let tests = Test::ALL
                .iter()
                .map(|test| (*test, test_name(*test, cx).into()))
                .collect();
            let (this, that) = (cx.entity().downgrade(), cx.entity().downgrade());
            bar = bar.child(
                h_flex()
                    .gap_1p5()
                    .child(choice(
                        "filter-column",
                        columns,
                        adding.column.as_ref(),
                        cx.say("열 고르기", "Choose a column"),
                        move |column, _, cx| {
                            this.update(cx, |this, cx| {
                                if let Some(adding) = &mut this.adding {
                                    adding.column = Some(column.clone());
                                }
                                cx.notify();
                            })
                            .ok();
                        },
                    ))
                    .child(choice(
                        "filter-test",
                        tests,
                        Some(&adding.test),
                        "",
                        move |test, _, cx| {
                            that.update(cx, |this, cx| {
                                if let Some(adding) = &mut this.adding {
                                    adding.test = *test;
                                }
                                cx.notify();
                            })
                            .ok();
                        },
                    ))
                    .when(adding.test.needs_value(), |this| {
                        this.child(div().w(rems(14.)).child(Input::new(&adding.value).small()))
                    })
                    .child(
                        Button::new("add-filter")
                            .primary()
                            .small()
                            .label(cx.say("적용", "Apply"))
                            .disabled(adding.column.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_filter(window, cx);
                            })),
                    )
                    .child(
                        Button::new("cancel-filter")
                            .ghost()
                            .small()
                            .label(cx.say("취소", "Cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.adding = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        Some(bar)
    }

    fn structure(&self, detail: &TableDetail, cx: &App) -> impl IntoElement + use<> {
        let mut page = v_flex().p_4().gap_6().text_sm();
        if let Some(comment) = &detail.comment {
            page = page.child(comment.clone());
        }
        let columns = detail.columns.iter().map(|column| {
            let fill = match (&column.default, &column.generated) {
                (_, Some(generated)) => generated.clone(),
                (Some(default), None) => default.clone(),
                (None, None) => String::new(),
            };
            let mut about = column.comment.clone().unwrap_or_default();
            if !column.values.is_empty() {
                let values = column.values.join(", ");
                about = if about.is_empty() {
                    values
                } else {
                    format!("{about} ({values})")
                };
            }
            Line {
                key: column.key_position.is_some(),
                cells: vec![
                    column.name.clone(),
                    column.type_name.clone(),
                    if column.nullable {
                        "NULL".to_owned()
                    } else {
                        String::new()
                    },
                    fill,
                    about,
                ],
            }
        });
        page = page.child(lines(
            cx.say("열", "Columns"),
            &[
                (cx.say("이름", "Name"), Some(rems(14.))),
                (cx.say("타입", "Type"), Some(rems(13.))),
                (cx.say("NULL", "NULL"), Some(rems(4.))),
                (cx.say("기본값", "Default"), Some(rems(14.))),
                (cx.say("설명", "Comment"), None),
            ],
            columns.collect(),
            cx,
        ));
        if !detail.indexes.is_empty() {
            let indexes = detail.indexes.iter().map(|index| Line {
                key: index.primary,
                cells: vec![
                    index.name.clone(),
                    if index.unique {
                        cx.say("유일", "unique").to_owned()
                    } else {
                        String::new()
                    },
                    index.on.clone(),
                ],
            });
            page = page.child(lines(
                cx.say("인덱스", "Indexes"),
                &[
                    (cx.say("이름", "Name"), Some(rems(18.))),
                    (cx.say("종류", "Kind"), Some(rems(5.))),
                    (cx.say("대상", "On"), None),
                ],
                indexes.collect(),
                cx,
            ));
        }
        let link = |link: &ForeignKey| Line {
            key: false,
            cells: vec![
                format!("{} ({})", link.table, link.columns.join(", ")),
                format!("{} ({})", link.other_table, link.other_columns.join(", ")),
                link.actions.clone(),
            ],
        };
        for (title, links) in [
            (cx.say("외래 키", "Foreign keys"), &detail.foreign_keys),
            (
                cx.say("이 테이블을 참조하는 곳", "Referenced by"),
                &detail.referenced_by,
            ),
        ] {
            if links.is_empty() {
                continue;
            }
            page = page.child(lines(
                title,
                &[
                    (cx.say("열", "Columns"), Some(rems(18.))),
                    (cx.say("참조 대상", "Refers to"), Some(rems(18.))),
                    (cx.say("동작", "Actions"), None),
                ],
                links.iter().map(link).collect(),
                cx,
            ));
        }
        for (title, rules) in [
            (cx.say("제약 조건", "Constraints"), &detail.constraints),
            (cx.say("트리거", "Triggers"), &detail.triggers),
        ] {
            if rules.is_empty() {
                continue;
            }
            let rule = |rule: &Definition| Line {
                key: false,
                cells: vec![rule.name.clone(), rule.sql.clone()],
            };
            page = page.child(lines(
                title,
                &[
                    (cx.say("이름", "Name"), Some(rems(18.))),
                    (cx.say("정의", "Definition"), None),
                ],
                rules.iter().map(rule).collect(),
                cx,
            ));
        }
        page.when(!detail.ddl.is_empty(), |this| {
            this.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(section_title("DDL"))
                            .child(Clipboard::new("copy-ddl").value(detail.ddl.clone())),
                    )
                    .child(code_block(detail.ddl.clone(), cx)),
            )
        })
    }

    fn problem(&self, error: &Error, cx: &mut Context<Self>) -> Div {
        div().p_3().child(
            error_box(error, cx)
                .child(
                    Button::new("again")
                        .outline()
                        .small()
                        .label(cx.say("다시 시도", "Try again"))
                        .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
                )
                .child(
                    Button::new("connection")
                        .ghost()
                        .small()
                        .label(cx.say("연결 설정…", "Connection settings…"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(database) = this.database(cx) {
                                DatabaseForm::edit(&database, window, cx);
                            }
                        })),
                ),
        )
    }
}

impl Render for TableTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(database) = self.database(cx) else {
            return div().into_any_element();
        };
        let body: AnyElement = match (&self.showing, &self.grid, &self.detail) {
            (Showing::Rows, Some((grid, _)), _) => div()
                .flex_1()
                .min_h_0()
                .child(grid.clone())
                .into_any_element(),
            (Showing::Structure, _, Some(detail)) => div()
                .id("structure")
                .flex_1()
                .min_h_0()
                .child(self.structure(detail, cx))
                .overflow_y_scrollbar()
                .into_any_element(),
            _ if self.error.is_some() => div().into_any_element(),
            _ => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .into_any_element(),
        };
        v_flex()
            .size_full()
            .child(self.toolbar(&database, cx))
            .children(
                (self.showing == Showing::Rows)
                    .then(|| self.filters(cx))
                    .flatten(),
            )
            .children(self.error.clone().map(|error| self.problem(&error, cx)))
            .child(body)
            .into_any_element()
    }
}

/// One line of a list in the structure of a table.
struct Line {
    key: bool,
    cells: Vec<String>,
}

fn lines(
    title: &str,
    heads: &[(&str, Option<Rems>)],
    lines: Vec<Line>,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let rows = lines.into_iter().map(|line| {
        line.cells
            .into_iter()
            .enumerate()
            .map(|(index, text)| {
                h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(theme.mono_font_size)
                    .when(index > 0, |this| this.text_color(theme.muted_foreground))
                    .when(index == 0 && line.key, |this| {
                        this.child(
                            icon(IconName::KeyRound)
                                .xsmall()
                                .flex_none()
                                .text_color(theme.muted_foreground),
                        )
                    })
                    .child(div().min_w_0().child(text))
                    .into_any_element()
            })
            .collect()
    });
    v_flex()
        .gap_2()
        .child(section_title(title.to_owned()))
        .child(listing(heads, rows, cx))
}

fn test_name(test: Test, cx: &App) -> &'static str {
    match test {
        Test::Is => cx.say("같음", "is"),
        Test::IsNot => cx.say("같지 않음", "is not"),
        Test::Contains => cx.say("포함", "contains"),
        Test::AtLeast => cx.say("이상", "at least"),
        Test::AtMost => cx.say("이하", "at most"),
        Test::IsNull => cx.say("NULL임", "is NULL"),
        Test::IsNotNull => cx.say("NULL 아님", "is not NULL"),
    }
}

fn filter_text(filter: &Filter, cx: &App) -> String {
    let Filter {
        column,
        test,
        value,
    } = filter;
    match test {
        Test::Is => format!("{column} = {value}"),
        Test::IsNot => format!("{column} ≠ {value}"),
        Test::AtLeast => format!("{column} ≥ {value}"),
        Test::AtMost => format!("{column} ≤ {value}"),
        Test::Contains => cx.say(
            format!("{column}에 ‘{value}’ 포함"),
            format!("{column} contains “{value}”"),
        ),
        Test::IsNull => format!("{column} = NULL"),
        Test::IsNotNull => format!("{column} ≠ NULL"),
    }
}
