//! The workbench. Everything in it belongs to one project and one environment at a
//! time: choosing another one swaps the databases, the tables and the open tabs.

use std::collections::HashMap;

use dopedb_core::browse::View;
use dopedb_core::catalog::TableName;
use dopedb_core::model::{Database, DatabaseId, Environment, ProjectId};
use dopedb_core::store::SqlTab as Stored;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tab::{Tab as TabItem, TabBar};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EntityId, FontWeight, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window, div, px,
};
use uuid::Uuid;

use crate::database_form::DatabaseForm;
use crate::explorer::Explorer;
use crate::forms::Prompt;
use crate::look::{empty, icon, tint};
use crate::services::Desk as _;
use crate::shell::{Go, NewSql, Page, go};
use crate::sql_tab::{SqlTab, sql_icon};
use crate::table_tab::{Showing, TableTab};

/// One project in one environment.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Place {
    pub project: ProjectId,
    pub environment: Environment,
}

impl Place {
    pub fn of(database: &Database) -> Self {
        Self {
            project: database.project_id,
            environment: database.environment,
        }
    }

    /// How the settings remember it.
    pub fn text(self) -> String {
        format!("{}/{}", self.project.0, self.environment.key())
    }

    pub fn parse(text: &str) -> Option<Self> {
        let (project, environment) = text.split_once('/')?;
        Some(Self {
            project: ProjectId(project.parse().ok()?),
            environment: Environment::parse(environment)?,
        })
    }
}

#[derive(Clone)]
enum Tab {
    Sql(Entity<SqlTab>),
    Table(Entity<TableTab>),
}

impl Tab {
    fn id(&self) -> EntityId {
        match self {
            Self::Sql(tab) => tab.entity_id(),
            Self::Table(tab) => tab.entity_id(),
        }
    }

    fn database(&self, cx: &App) -> DatabaseId {
        match self {
            Self::Sql(tab) => tab.read(cx).database,
            Self::Table(tab) => tab.read(cx).database,
        }
    }

    fn title(&self, cx: &App) -> SharedString {
        match self {
            Self::Sql(tab) => tab.read(cx).title(cx),
            Self::Table(tab) => tab.read(cx).table.name.clone().into(),
        }
    }

    fn is_busy(&self, cx: &App) -> bool {
        match self {
            Self::Sql(tab) => tab.read(cx).is_running(),
            Self::Table(tab) => tab.read(cx).is_loading(),
        }
    }

    fn status(&self, cx: &App) -> Option<SharedString> {
        match self {
            Self::Sql(tab) => tab.read(cx).status(cx),
            Self::Table(tab) => tab.read(cx).status(cx),
        }
    }
}

pub struct Work {
    place: Option<Place>,
    /// The database last used in each place.
    chosen: HashMap<Place, DatabaseId>,
    /// The tabs of every place, in the order a person sees them.
    tabs: Vec<(Tab, Subscription)>,
    front: HashMap<Place, EntityId>,
    closed: Vec<Stored>,
    explorer: Entity<Explorer>,
    _library: Subscription,
}

impl Work {
    pub fn new(
        stored: Vec<Stored>,
        place: Option<Place>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let library = cx.library_entity();
        let mut this = Self {
            place: None,
            chosen: HashMap::new(),
            tabs: Vec::new(),
            front: HashMap::new(),
            closed: Vec::new(),
            explorer: cx.new(|cx| Explorer::new(window, cx)),
            _library: cx.observe(&library, |this, _, cx| this.follow_library(cx)),
        };
        for stored in stored {
            this.add_sql(stored, window, cx);
        }
        this.place = place;
        this.follow_library(cx);
        this
    }

    /// Projects and databases may be gone, moved, or there for the first time.
    fn follow_library(&mut self, cx: &mut Context<Self>) {
        let library = cx.library();
        self.tabs
            .retain(|(tab, _)| library.database(tab.database(cx)).is_some());
        let known = |place: &Place| library.project(place.project).is_some();
        self.place = self.place.filter(known).or_else(|| {
            let database = library.databases.first();
            database.map(Place::of).or_else(|| {
                Some(Place {
                    project: library.projects.first()?.id,
                    environment: Environment::Development,
                })
            })
        });
        self.follow(cx);
    }

    fn tabs_here<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a Tab> {
        self.tabs.iter().map(|(tab, _)| tab).filter(|tab| {
            let database = cx.library().database(tab.database(cx));
            database.map(Place::of) == self.place && self.place.is_some()
        })
    }

    fn front(&self, cx: &App) -> Option<Tab> {
        let front = self.place.and_then(|place| self.front.get(&place));
        self.tabs_here(cx)
            .find(|tab| Some(&tab.id()) == front)
            .or_else(|| self.tabs_here(cx).last())
            .cloned()
    }

    /// The database the explorer shows: that of the tab in front, or the last chosen.
    fn database(&self, cx: &App) -> Option<DatabaseId> {
        let place = self.place?;
        let here = |id: &DatabaseId| {
            cx.library()
                .database(*id)
                .is_some_and(|database| Place::of(database) == place)
        };
        self.chosen.get(&place).copied().filter(here).or_else(|| {
            let mut databases = cx.library().at(place.project, place.environment);
            databases.next().map(|database| database.id)
        })
    }

    /// Bring the explorer in line with the tab in front.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let (place, database) = (self.place, self.database(cx));
        let table = match self.front(cx) {
            Some(Tab::Table(tab)) if Some(tab.read(cx).database) == database => {
                Some(tab.read(cx).table.clone())
            }
            _ => None,
        };
        self.explorer.update(cx, |explorer, cx| {
            explorer.show(place, database, table, cx);
        });
        cx.notify();
    }

    pub fn show_place(&mut self, to: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.place = Some(to);
        let core = cx.core();
        let remembering =
            cx.work(async move { core.store().set_setting("place", &to.text()).await });
        remembering.detach();
        self.follow(cx);
        self.focus_front(window, cx);
    }

    pub fn show_database(&mut self, id: DatabaseId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = cx.library().database(id).map(Place::of) else {
            return;
        };
        self.chosen.insert(place, id);
        self.show_place(place, window, cx);
    }

    fn add(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let watching = match &tab {
            Tab::Sql(tab) => cx.observe(tab, |_, _, cx| cx.notify()),
            Tab::Table(tab) => cx.observe(tab, |_, _, cx| cx.notify()),
        };
        self.tabs.push((tab, watching));
    }

    fn add_sql(&mut self, stored: Stored, window: &mut Window, cx: &mut Context<Self>) -> Tab {
        let tab = Tab::Sql(cx.new(|cx| SqlTab::new(stored, window, cx)));
        self.add(tab.clone(), cx);
        tab
    }

    fn bring_front(&mut self, tab: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        let id = tab.database(cx);
        if let Some(place) = cx.library().database(id).map(Place::of) {
            self.front.insert(place, tab.id());
        }
        self.show_database(id, window, cx);
    }

    fn focus_front(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Tab::Sql(tab)) = self.front(cx) {
            // The editor has to be on screen before it can take the focus.
            window.defer(cx, move |window, cx| {
                tab.update(cx, |tab, cx| tab.focus(window, cx));
            });
        }
    }

    pub fn open_sql(
        &mut self,
        database: DatabaseId,
        title: String,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stored = Stored {
            id: Uuid::new_v4(),
            database_id: database,
            title,
            sql,
        };
        let core = cx.core();
        let saved = stored.clone();
        cx.work(async move { core.store().save_sql_tab(&saved).await })
            .detach();
        let tab = self.add_sql(stored, window, cx);
        self.bring_front(&tab, window, cx);
    }

    /// An empty tab for the database at hand.
    pub fn new_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(database) = self.database(cx) {
            self.open_sql(database, String::new(), String::new(), window, cx);
        }
    }

    pub fn open_table(
        &mut self,
        database: DatabaseId,
        table: TableName,
        view: View,
        showing: Showing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.tabs.iter().find_map(|(tab, _)| match tab {
            Tab::Table(entity) => {
                let open = entity.read(cx);
                let same = open.database == database
                    && open.table == table
                    && (view == View::default() || view == *open.view());
                same.then(|| tab.clone())
            }
            Tab::Sql(_) => None,
        });
        if let Some(tab) = open {
            if let Tab::Table(entity) = &tab
                && showing != entity.read(cx).showing()
                && showing == Showing::Structure
            {
                entity.update(cx, |tab, cx| tab.show_as(showing, cx));
            }
            self.bring_front(&tab, window, cx);
            return;
        }
        let new = cx.new(|cx| TableTab::new(database, table, view, showing, window, cx));
        let place = cx.library().database(database).map(Place::of);
        let passing = self.tabs.iter().position(|(tab, _)| match tab {
            Tab::Table(tab) => {
                let tab = tab.read(cx);
                tab.passing && cx.library().database(tab.database).map(Place::of) == place
            }
            Tab::Sql(_) => false,
        });
        let tab = Tab::Table(new);
        self.add(tab.clone(), cx);
        if let Some(index) = passing {
            // The table that was only looked at makes room for this one.
            drop(self.tabs.swap_remove(index));
        }
        self.bring_front(&tab, window, cx);
    }

    fn close(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let here: Vec<EntityId> = self.tabs_here(cx).map(Tab::id).collect();
        let was_front = self.front(cx).is_some_and(|tab| tab.id() == id);
        let Some(index) = self.tabs.iter().position(|(tab, _)| tab.id() == id) else {
            return;
        };
        let (tab, _) = self.tabs.remove(index);
        match &tab {
            Tab::Table(tab) => tab.update(cx, |tab, cx| tab.stop(cx)),
            Tab::Sql(tab) => {
                let tab = tab.read(cx);
                tab.stop();
                if !tab.is_blank(cx) {
                    self.closed.push(tab.stored(cx));
                }
                let (core, id) = (cx.core(), tab.id);
                cx.work(async move { core.store().remove_sql_tab(id).await })
                    .detach();
            }
        }
        if was_front && let Some(place) = self.place {
            let at = here.iter().position(|other| *other == id).unwrap_or(0);
            let next = here
                .get(at + 1)
                .or(at.checked_sub(1).and_then(|at| here.get(at)));
            match next {
                Some(next) => self.front.insert(place, *next),
                None => self.front.remove(&place),
            };
        }
        match self.front(cx) {
            Some(tab) => self.bring_front(&tab, window, cx),
            None => self.follow(cx),
        }
    }

    pub fn close_front(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.front(cx) {
            self.close(tab.id(), window, cx);
        }
    }

    /// Bring back the SQL of the tab closed last.
    pub fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(closed) = self.closed.pop() {
            if cx.library().database(closed.database_id).is_some() {
                self.open_sql(closed.database_id, closed.title, closed.sql, window, cx);
                return;
            }
        }
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.front(cx) {
            Some(Tab::Table(tab)) => tab.update(cx, |tab, cx| tab.load(window, cx)),
            _ => self
                .explorer
                .update(cx, |explorer, cx| explorer.read(true, cx)),
        }
    }

    fn rename(tab: &Entity<SqlTab>, window: &mut Window, cx: &mut App) {
        let tab = tab.clone();
        let name = tab.read(cx).name().to_owned();
        Prompt::open(
            cx.say("탭 이름 바꾸기", "Rename tab"),
            cx.say("탭 이름", "Tab name"),
            &name,
            cx.say("바꾸기", "Rename"),
            move |name, cx| {
                tab.update(cx, |tab, cx| tab.rename(name, cx));
                Task::ready(Ok(()))
            },
            window,
            cx,
        );
    }

    // ---- Drawing -----------------------------------------------------------

    fn tab_bar(&self, front: Option<&Tab>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tabs: Vec<Tab> = self.tabs_here(cx).cloned().collect();
        let selected = tabs
            .iter()
            .position(|tab| Some(tab.id()) == front.map(Tab::id));
        let items = tabs.iter().enumerate().map(|(index, tab)| {
            let id = tab.id();
            let mark: AnyElement = if tab.is_busy(cx) {
                Spinner::new().xsmall().into_any_element()
            } else {
                match tab {
                    Tab::Sql(_) => sql_icon().xsmall().into_any_element(),
                    Tab::Table(_) => icon(IconName::Table2).xsmall().into_any_element(),
                }
            };
            TabItem::new()
                .label(tab.title(cx))
                .prefix(div().pl_2().child(mark))
                .suffix(
                    div().pr_1().child(
                        Button::new(("close-tab", index))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip(cx.say("탭 닫기", "Close tab"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close(id, window, cx);
                            })),
                    ),
                )
        });
        let (clicked, menu_tabs, work) = (tabs.clone(), tabs.clone(), cx.entity().downgrade());
        TabBar::new("tabs")
            .menu(true)
            .max_width(px(240.))
            .when_some(selected, TabBar::selected_index)
            .children(items)
            .on_click(cx.listener(move |this, index: &usize, window, cx| {
                if let Some(tab) = clicked.get(*index) {
                    this.bring_front(tab, window, cx);
                }
            }))
            .context_menu(move |index, mut menu, _, cx| {
                let Some(tab) = menu_tabs.get(index).cloned() else {
                    return menu;
                };
                if let Tab::Sql(sql) = &tab {
                    let sql = sql.clone();
                    menu = menu
                        .item(
                            PopupMenuItem::new(cx.say("이름 바꾸기…", "Rename…"))
                                .icon(icon(IconName::Pencil))
                                .on_click(move |_, window, cx| Self::rename(&sql, window, cx)),
                        )
                        .separator();
                }
                let id = tab.id();
                let others: Vec<EntityId> = menu_tabs
                    .iter()
                    .map(Tab::id)
                    .filter(|other| *other != id)
                    .collect();
                let (one, rest) = (work.clone(), work.clone());
                menu.item(PopupMenuItem::new(cx.say("닫기", "Close")).on_click(
                    move |_, window, cx| {
                        one.update(cx, |this, cx| this.close(id, window, cx)).ok();
                    },
                ))
                .item(
                    PopupMenuItem::new(cx.say("다른 탭 모두 닫기", "Close other tabs"))
                        .disabled(others.is_empty())
                        .on_click(move |_, window, cx| {
                            rest.update(cx, |this, cx| {
                                for id in &others {
                                    this.close(*id, window, cx);
                                }
                            })
                            .ok();
                        }),
                )
            })
            .suffix(
                h_flex().px_1().child(
                    Button::new("new-tab")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .tooltip_with_action(cx.say("새 SQL 탭", "New SQL tab"), &NewSql, None)
                        .on_click(cx.listener(|this, _, window, cx| this.new_sql(window, cx))),
                ),
            )
    }

    /// Where all of this happens, in the color of the environment.
    fn status_bar(&self, front: Option<&Tab>, cx: &App) -> Option<impl IntoElement + use<>> {
        let place = self.place?;
        let tint = tint(place.environment, cx);
        let project = cx.library().project(place.project)?.name.clone();
        let database = self.database(cx).and_then(|id| cx.library().database(id));
        let mut about = vec![project];
        if let Some(database) = database {
            about.push(database.name.clone());
            about.push(database.engine().name().to_owned());
            if database.environment.is_guarded() {
                let lock = if database.writes_locked {
                    cx.say("쓰기 잠김", "Writes locked")
                } else {
                    cx.say("쓰기 열림", "Writes open")
                };
                about.push(lock.to_owned());
            }
        }
        Some(
            h_flex()
                .flex_none()
                .h_6()
                .px_3()
                .gap_2()
                .text_xs()
                .bg(tint.soft)
                .text_color(tint.text)
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .child(place.environment.name(cx.lang())),
                )
                .child(div().min_w_0().truncate().child(about.join("  ·  ")))
                .child(div().flex_1())
                .children(front.and_then(|tab| tab.status(cx))),
        )
    }

    fn nothing_open(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(place) = self.place else {
            return div().into_any_element();
        };
        if self.database(cx).is_some() {
            return empty(
                IconName::FileCode,
                cx.say("열린 탭이 없습니다", "No open tabs"),
                cx.say(
                    "왼쪽에서 테이블을 고르거나 새 SQL 탭을 여세요. 탭은 환경마다 따로 열립니다.",
                    "Choose a table on the left or open a new SQL tab. Every environment has tabs of its own.",
                ),
                cx,
            )
            .child(
                Button::new("first-sql")
                    .outline()
                    .icon(IconName::Plus)
                    .label(cx.say("새 SQL 탭", "New SQL tab"))
                    .on_click(cx.listener(|this, _, window, cx| this.new_sql(window, cx))),
            )
            .into_any_element();
        }
        let name = place.environment.name(cx.lang());
        empty(
            IconName::Database,
            cx.say(
                format!("{name} 환경에 DB가 없습니다"),
                format!("No databases in {name}"),
            ),
            cx.say(
                "이 프로젝트의 이 환경에서 쓰는 DB를 추가하세요.",
                "Add the databases this project uses in this environment.",
            ),
            cx,
        )
        .child(
            Button::new("first-database")
                .primary()
                .icon(IconName::Plus)
                .label(cx.say("DB 추가", "Add database"))
                .on_click(move |_, window, cx| {
                    DatabaseForm::add(place.project, place.environment, window, cx);
                }),
        )
        .into_any_element()
    }
}

impl Render for Work {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.place.is_none() {
            return empty(
                IconName::Layers,
                cx.say("아직 프로젝트가 없습니다", "There is no project yet"),
                cx.say(
                    "프로젝트를 만들고 환경마다 DB를 추가하면 여기에서 작업할 수 있습니다.",
                    "Create a project and add its databases, then work with them here.",
                ),
                cx,
            )
            .child(
                Button::new("to-projects")
                    .primary()
                    .label(cx.say("프로젝트로 가기", "Go to projects"))
                    .on_click(|_, window, cx| go(Go::Page(Page::Projects), window, cx)),
            )
            .into_any_element();
        }
        let front = self.front(cx);
        let content = match &front {
            Some(Tab::Sql(tab)) => tab.clone().into_any_element(),
            Some(Tab::Table(tab)) => tab.clone().into_any_element(),
            None => self.nothing_open(cx),
        };
        v_flex()
            .size_full()
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("work")
                        .child(
                            resizable_panel()
                                .size(px(264.))
                                .size_range(px(220.)..px(480.))
                                .fixed()
                                .child(self.explorer.clone()),
                        )
                        .child(
                            resizable_panel().child(
                                v_flex()
                                    .size_full()
                                    .when(front.is_some(), |this| {
                                        this.child(self.tab_bar(front.as_ref(), cx))
                                    })
                                    .child(div().flex_1().min_h_0().child(content)),
                            ),
                        ),
                ),
            )
            .children(self.status_bar(front.as_ref(), cx))
            .into_any_element()
    }
}
