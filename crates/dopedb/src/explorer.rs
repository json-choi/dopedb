//! The left side of the workbench: which project, which environment, which database,
//! and the tables in it.

use std::ops::Range;
use std::sync::Arc;

use dopedb_core::app::{Catalog, Event};
use dopedb_core::browse::View;
use dopedb_core::catalog::{Kind, Table, TableName};
use dopedb_core::error::{Error, ErrorKind};
use dopedb_core::model::{Database, DatabaseId, Environment};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Div, Entity, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems, uniform_list,
};

use crate::board::{database_menu, database_menu_button};
use crate::database_form::DatabaseForm;
use crate::forms::{choice, segment, segments};
use crate::look::{Reachable as _, count, engine_mark, error_box, icon, tint};
use crate::services::{Desk as _, on_new_lang};
use crate::shell::{Go, go};
use crate::table_tab::Showing;
use crate::work::Place;

pub struct Explorer {
    place: Option<Place>,
    database: Option<DatabaseId>,
    /// The table of the tab in front.
    table: Option<TableName>,
    tables: Tables,
    search: Entity<InputState>,
    _lang: Subscription,
    _typed: Subscription,
    _news: Subscription,
}

enum Tables {
    Unread,
    Reading,
    Read(Arc<Catalog>),
    Failed(Error),
}

impl Explorer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = |cx: &App| cx.say("테이블 찾기", "Find a table");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(hint(cx)));
        let news = cx.news();
        Self {
            _lang: on_new_lang(window, cx, move |this, window, cx| {
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(hint(cx), window, cx);
                });
            }),
            _typed: cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.open_first(window, cx),
                _ => {}
            }),
            _news: cx.subscribe(&news, |this, _, event, cx| {
                if this.database.is_some_and(|id| *event == Event::Catalog(id)) {
                    this.read(false, cx);
                }
            }),
            place: None,
            database: None,
            table: None,
            tables: Tables::Unread,
            search,
        }
    }

    /// Follow what the workbench shows.
    pub fn show(
        &mut self,
        place: Option<Place>,
        database: Option<DatabaseId>,
        table: Option<TableName>,
        cx: &mut Context<Self>,
    ) {
        self.place = place;
        self.table = table;
        if self.database != database {
            self.database = database;
            self.tables = Tables::Unread;
            self.read(false, cx);
        }
        cx.notify();
    }

    /// Read the tables, from the database itself when they have to be `fresh`.
    pub fn read(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let Some(database) = self
            .database
            .and_then(|id| cx.library().database(id))
            .cloned()
        else {
            return;
        };
        if fresh || !matches!(self.tables, Tables::Read(_)) {
            self.tables = Tables::Reading;
            cx.notify();
        }
        let (core, id) = (cx.core(), database.id);
        let reading = cx.work(async move { core.catalog(&database, fresh).await });
        cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                if this.database == Some(id) {
                    this.tables = read.map_or_else(Tables::Failed, Tables::Read);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    // ---- Drawing -----------------------------------------------------------

    fn where_(&self, place: Place, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let projects = cx
            .library()
            .projects
            .iter()
            .map(|project| (project.id, project.name.clone().into()))
            .collect();
        let mut environments = segments(cx);
        for environment in Environment::ALL {
            let selected = place.environment == environment;
            let any = cx.library().at(place.project, environment).next().is_some();
            let to = Place {
                environment,
                ..place
            };
            environments = environments.child(
                segment(
                    ("environment", environment as usize),
                    selected,
                    environment.short_name(cx.lang()),
                    cx,
                )
                .when(selected, |this| {
                    this.bg(tint(environment, cx).soft)
                        .text_color(tint(environment, cx).text)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!selected && !any, |this| this.opacity(0.55))
                .on_click(move |_, window, cx| go(Go::Place(to), window, cx)),
            );
        }
        v_flex()
            .flex_none()
            .p_2()
            .gap_2()
            .child(choice(
                "project",
                projects,
                Some(&place.project),
                "",
                move |project, window, cx| {
                    let to = Place {
                        project: *project,
                        ..place
                    };
                    go(Go::Place(to), window, cx);
                },
            ))
            .child(environments)
    }

    fn head(title: SharedString, cx: &App) -> Div {
        h_flex()
            .flex_none()
            .h_7()
            .pl_3()
            .pr_1p5()
            .justify_between()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().muted_foreground)
            .child(title)
    }

    fn databases(&self, place: Place, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let databases: Vec<Database> = cx
            .library()
            .at(place.project, place.environment)
            .cloned()
            .collect();
        let rows = databases.into_iter().map(|database| {
            let selected = self.database == Some(database.id);
            let id = database.id;
            let menu_database = database.clone();
            let name = database.name.clone();
            let group = SharedString::from(format!("explorer-database-{id}"));
            line(
                ("explorer-database", id.0.as_u128() as u64),
                name,
                selected,
                cx,
            )
            .reachable(cx)
            .group(group.clone())
            .relative()
            .child(engine_mark(database.engine(), cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(database.name.clone()),
            )
            .child(database_menu_button(&database, group, cx))
            .on_click(move |_, window, cx| go(Go::Database(id), window, cx))
            .context_menu(move |menu, _, cx| database_menu(menu, &menu_database, cx))
        });
        v_flex()
            .flex_none()
            .child(
                Self::head(cx.say("DB", "Databases").into(), cx).child(
                    Button::new("add-database")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Plus)
                        .tooltip(cx.say("DB 추가", "Add database"))
                        .on_click(move |_, window, cx| {
                            DatabaseForm::add(place.project, place.environment, window, cx);
                        }),
                ),
            )
            .child(
                v_flex()
                    .id("explorer-databases")
                    .px_1p5()
                    .max_h(rems(14.))
                    .children(rows)
                    .overflow_y_scrollbar(),
            )
    }

    /// The tables whose name has what was typed, by their place in the outline.
    fn found(&self, catalog: &Catalog, cx: &App) -> Vec<usize> {
        let typed = self.search.read(cx).value().trim().to_lowercase();
        let tables = catalog.outline.tables.iter().enumerate();
        tables
            .filter(|(_, table)| table.name.to_string().to_lowercase().contains(&typed))
            .map(|(index, _)| index)
            .collect()
    }

    fn open_first(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(database), Tables::Read(catalog)) = (self.database, &self.tables) else {
            return;
        };
        if let Some(first) = self.found(catalog, cx).first() {
            let table = catalog.outline.tables[*first].name.clone();
            let to = Go::Table {
                database,
                table,
                view: View::default(),
                showing: Showing::Rows,
            };
            go(to, window, cx);
        }
    }

    fn table_list(&self, database: DatabaseId, cx: &mut Context<Self>) -> AnyElement {
        let quiet = |text: &'static str| {
            div()
                .px_3()
                .py_1()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let catalog = match &self.tables {
            Tables::Unread => return div().into_any_element(),
            Tables::Reading => {
                return h_flex()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(Spinner::new().small())
                    .child(cx.say("테이블을 읽는 중…", "Reading the tables…"))
                    .into_any_element();
            }
            Tables::Failed(error) => {
                let settings = matches!(error.kind, ErrorKind::Login | ErrorKind::Connect);
                return v_flex()
                    .p_2()
                    .gap_2()
                    .child(error_box(error, cx))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("read-again")
                                    .outline()
                                    .small()
                                    .label(cx.say("다시 시도", "Try again"))
                                    .on_click(cx.listener(|this, _, _, cx| this.read(true, cx))),
                            )
                            .when(settings, |this| {
                                this.child(
                                    Button::new("explorer-settings")
                                        .ghost()
                                        .small()
                                        .label(cx.say("연결 설정…", "Connection settings…"))
                                        .on_click(move |_, window, cx| {
                                            let database = cx.library().database(database).cloned();
                                            if let Some(database) = database {
                                                DatabaseForm::edit(&database, window, cx);
                                            }
                                        }),
                                )
                            }),
                    )
                    .into_any_element();
            }
            Tables::Read(catalog) => Arc::clone(catalog),
        };
        if catalog.outline.tables.is_empty() {
            return quiet(cx.say("테이블이 없습니다.", "There are no tables.")).into_any_element();
        }
        let found = self.found(&catalog, cx);
        if found.is_empty() {
            return quiet(cx.say("맞는 테이블이 없습니다.", "No table matches."))
                .into_any_element();
        }
        let current = self.table.clone();
        uniform_list("tables", found.len(), move |range: Range<usize>, _, cx| {
            found[range]
                .iter()
                .map(|index| {
                    let table = &catalog.outline.tables[*index];
                    let selected = current.as_ref() == Some(&table.name);
                    let schema = catalog.outline.default_schema.as_deref();
                    table_line(*index, table, database, schema, selected, cx)
                })
                .collect()
        })
        .size_full()
        .px_1p5()
        .into_any_element()
    }
}

/// A row of the explorer that can be chosen.
fn line(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> gpui_kit::base::ObservedElement<gpui_kit::Stateful<Div>> {
    let theme = cx.theme();
    h_flex()
        .id(id)
        .role(Role::ListItem)
        .aria_label(label)
        .aria_selected(selected)
        .test_support()
        .w_full()
        .h_7()
        .px_1p5()
        .gap_2()
        .rounded(theme.radius)
        .text_sm()
        .map(|this| {
            if selected {
                this.bg(theme.secondary_active)
            } else {
                this.hover(|this| this.bg(theme.accent))
            }
        })
}

fn table_line(
    index: usize,
    table: &Table,
    database: DatabaseId,
    default_schema: Option<&str>,
    selected: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let kind = match table.kind {
        Kind::Table | Kind::ForeignTable => IconName::Table2,
        Kind::View | Kind::MaterializedView => IconName::Eye,
    };
    let name = if table.name.schema.as_deref() == default_schema {
        table.name.name.clone()
    } else {
        table.name.to_string()
    };
    let open = |showing: Showing| Go::Table {
        database,
        table: table.name.clone(),
        view: View::default(),
        showing,
    };
    let (rows, structure) = (open(Showing::Rows), open(Showing::Structure));
    let full_name = table.name.to_string();
    line(("table", index), full_name.clone(), selected, cx)
        .child(icon(kind).xsmall().text_color(cx.theme().muted_foreground))
        .child(div().flex_1().min_w_0().truncate().child(name))
        .children(table.rows.map(|rows| {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(short_count(rows))
        }))
        .on_click({
            let rows = rows.clone();
            move |_, window, cx| go(rows.clone(), window, cx)
        })
        .context_menu(move |menu, _, cx| {
            let (rows, structure, full_name) = (rows.clone(), structure.clone(), full_name.clone());
            menu.item(
                PopupMenuItem::new(cx.say("데이터 보기", "Show data"))
                    .icon(icon(IconName::Table2))
                    .on_click(move |_, window, cx| go(rows.clone(), window, cx)),
            )
            .item(
                PopupMenuItem::new(cx.say("구조 보기", "Show structure"))
                    .icon(icon(IconName::Columns3))
                    .on_click(move |_, window, cx| go(structure.clone(), window, cx)),
            )
            .separator()
            .item(
                PopupMenuItem::new(cx.say("이름 복사", "Copy name"))
                    .icon(icon(IconName::Copy))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(full_name.clone()));
                    }),
            )
        })
}

/// `12,345` as `12K`: next to a name only the size matters.
fn short_count(number: u64) -> String {
    match number {
        0..10_000 => count(number),
        10_000..1_000_000 => format!("{}K", number / 1_000),
        1_000_000..1_000_000_000 => format!("{:.1}M", number as f64 / 1e6),
        _ => format!("{:.1}B", number as f64 / 1e9),
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(place) = self.place else {
            return div().into_any_element();
        };
        let mut side = v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(self.where_(place, cx))
            .child(self.databases(place, cx));
        if let Some(database) = self.database {
            let title = match &self.tables {
                Tables::Read(catalog) => {
                    let tables = count(catalog.outline.tables.len() as u64);
                    cx.say(format!("테이블 {tables}"), format!("Tables {tables}"))
                }
                _ => cx.say("테이블", "Tables").to_owned(),
            };
            side = side
                .child(
                    Self::head(title.into(), cx).mt_2().child(
                        Button::new("refresh-tables")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .tooltip(cx.say("테이블 다시 읽기", "Read the tables again"))
                            .on_click(cx.listener(|this, _, _, cx| this.read(true, cx))),
                    ),
                )
                .child(
                    div().flex_none().px_2().pb_1p5().child(
                        Input::new(&self.search)
                            .small()
                            .cleanable(true)
                            .prefix(icon(IconName::Search).text_color(cx.theme().muted_foreground)),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.table_list(database, cx)),
                );
        }
        side.into_any_element()
    }
}
