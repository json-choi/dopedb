//! The window: its title bar, the page below it, getting from one place to another,
//! and the shortcuts that work everywhere.

use dopedb_core::browse::View;
use dopedb_core::catalog::TableName;
use dopedb_core::model::DatabaseId;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, Theme, TitleBar, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, IntoElement, Menu, MenuItem,
    OsAction, ParentElement as _, Render, Styled as _, Subscription, Window, actions, div,
};

use crate::activity::ActivityPage;
use crate::ai_page::AiPage;
use crate::board::Board;
use crate::look::{self, waiting};
use crate::palette;
use crate::services::{Desk as _, Saved};
use crate::settings::SettingsPage;
use crate::table_tab::Showing;
use crate::work::{Place, Work};

actions!(
    dopedb,
    [
        NewSql,
        CloseTab,
        ReopenTab,
        Refresh,
        ShowProjects,
        ShowWork,
        ShowAi,
        ShowActivity,
        ShowSettings,
        Find,
        Quit
    ]
);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Projects,
    Work,
    Ai,
    Activity,
    Settings,
}

/// Somewhere a click can lead.
#[derive(Clone)]
pub enum Go {
    Page(Page),
    Place(Place),
    Database(DatabaseId),
    Table {
        database: DatabaseId,
        table: TableName,
        view: View,
        showing: Showing,
    },
    /// A new tab with this SQL. Nothing runs by itself.
    Sql {
        database: DatabaseId,
        title: String,
        sql: String,
    },
    /// What happened, in one database or in all.
    Activity(Option<DatabaseId>),
}

pub struct Shell {
    page: Page,
    board: Entity<Board>,
    work: Entity<Work>,
    ai: Entity<AiPage>,
    activity: Entity<ActivityPage>,
    settings: Entity<SettingsPage>,
    _ai: Subscription,
    _appearance: Subscription,
}

struct Current {
    shell: Entity<Shell>,
    window: AnyWindowHandle,
}

impl Global for Current {}

/// Show something, from wherever the click was.
pub fn go(to: Go, window: &mut Window, cx: &mut App) {
    // The view that was clicked may still be busy; let it finish first.
    window.defer(cx, move |window, cx| {
        let shell = cx.global::<Current>().shell.clone();
        shell.update(cx, |shell, cx| shell.go(to, window, cx));
    });
}

/// A shortcut with the key that starts shortcuts here: Command on a Mac, else Control.
macro_rules! main_key {
    ($key:literal, $action:expr, $context:expr) => {
        gpui_kit::KeyBinding::new(
            if cfg!(target_os = "macos") {
                concat!("cmd-", $key)
            } else {
                concat!("ctrl-", $key)
            },
            $action,
            $context,
        )
    };
}
pub(crate) use main_key;

/// The keys, the menus, and what they do. Nothing happens behind an open dialog.
pub fn bind(cx: &mut App) {
    crate::sql_tab::bind_keys(cx);
    cx.bind_keys([
        main_key!("t", NewSql, None),
        main_key!("w", CloseTab, None),
        main_key!("shift-t", ReopenTab, None),
        main_key!("k", Find, None),
        main_key!("r", Refresh, None),
        main_key!("1", ShowProjects, None),
        main_key!("2", ShowWork, None),
        main_key!("3", ShowAi, None),
        main_key!("4", ShowActivity, None),
        main_key!(",", ShowSettings, None),
        main_key!("q", Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &ShowProjects, cx| {
        from_anywhere(cx, |_, w, cx| go(Go::Page(Page::Projects), w, cx))
    });
    cx.on_action(|_: &ShowWork, cx| from_anywhere(cx, |_, w, cx| go(Go::Page(Page::Work), w, cx)));
    cx.on_action(|_: &ShowAi, cx| from_anywhere(cx, |_, w, cx| go(Go::Page(Page::Ai), w, cx)));
    cx.on_action(|_: &ShowActivity, cx| {
        from_anywhere(cx, |_, w, cx| go(Go::Activity(None), w, cx))
    });
    cx.on_action(|_: &ShowSettings, cx| {
        from_anywhere(cx, |_, w, cx| go(Go::Page(Page::Settings), w, cx))
    });
    cx.on_action(|_: &Find, cx| from_anywhere(cx, |_, w, cx| palette::open(w, cx)));
    cx.on_action(|_: &NewSql, cx| in_work(cx, |work, w, cx| work.new_sql(w, cx)));
    cx.on_action(|_: &CloseTab, cx| in_work(cx, |work, w, cx| work.close_front(w, cx)));
    cx.on_action(|_: &ReopenTab, cx| in_work(cx, |work, w, cx| work.reopen(w, cx)));
    cx.on_action(|_: &Refresh, cx| in_work(cx, |work, w, cx| work.refresh(w, cx)));
}

pub fn set_menus(cx: &mut App) {
    use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    let menus = vec![
        Menu::new("DopeDB").items([
            MenuItem::action(cx.say("설정…", "Settings…"), ShowSettings),
            MenuItem::separator(),
            MenuItem::action(cx.say("DopeDB 종료", "Quit DopeDB"), Quit),
        ]),
        Menu::new(cx.say("파일", "File")).items([
            MenuItem::action(cx.say("새 SQL 탭", "New SQL Tab"), NewSql),
            MenuItem::action(cx.say("닫은 탭 다시 열기", "Reopen Closed Tab"), ReopenTab),
            MenuItem::separator(),
            MenuItem::action(cx.say("탭 닫기", "Close Tab"), CloseTab),
        ]),
        Menu::new(cx.say("편집", "Edit")).items([
            MenuItem::os_action(cx.say("실행 취소", "Undo"), Undo, OsAction::Undo),
            MenuItem::os_action(cx.say("다시 실행", "Redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(cx.say("잘라내기", "Cut"), Cut, OsAction::Cut),
            MenuItem::os_action(cx.say("복사", "Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(cx.say("붙여넣기", "Paste"), Paste, OsAction::Paste),
            MenuItem::os_action(
                cx.say("모두 선택", "Select All"),
                SelectAll,
                OsAction::SelectAll,
            ),
        ]),
        Menu::new(cx.say("보기", "View")).items([
            MenuItem::action(cx.say("프로젝트", "Projects"), ShowProjects),
            MenuItem::action(cx.say("작업", "Work"), ShowWork),
            MenuItem::action("AI", ShowAi),
            MenuItem::action(cx.say("기록", "Activity"), ShowActivity),
            MenuItem::separator(),
            MenuItem::action(cx.say("DB·테이블 찾기…", "Find a Database or Table…"), Find),
            MenuItem::action(cx.say("새로 고침", "Refresh"), Refresh),
        ]),
    ];
    cx.set_menus(menus);
}

/// Actions reach the app without a window, and while the window is still busy.
fn from_anywhere(cx: &mut App, act: impl FnOnce(&Entity<Shell>, &mut Window, &mut App) + 'static) {
    cx.defer(move |cx| {
        let Some(current) = cx.try_global::<Current>() else {
            return;
        };
        let (shell, window) = (current.shell.clone(), current.window);
        window
            .update(cx, |_, window, cx| {
                if !window.has_active_dialog(cx) {
                    act(&shell, window, cx);
                }
            })
            .ok();
    });
}

fn in_work(cx: &mut App, act: impl FnOnce(&mut Work, &mut Window, &mut Context<Work>) + 'static) {
    from_anywhere(cx, |shell, window, cx| {
        let work = shell.read(cx).work.clone();
        shell.update(cx, |shell, cx| {
            shell.page = Page::Work;
            cx.notify();
        });
        work.update(cx, |work, cx| act(work, window, cx));
    });
}

impl Shell {
    pub fn open(saved: Saved, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let work = cx.new(|cx| Work::new(saved.tabs, saved.place, window, cx));
        let ai = cx.new(|cx| AiPage::new(window, cx));
        let shell = cx.new(|cx| Self {
            _ai: cx.observe(&ai, |_, _, cx| cx.notify()),
            _appearance: cx.observe_window_appearance(window, |_, window, cx| {
                if look::mode(cx).is_none() {
                    Theme::sync_system_appearance(Some(window), cx);
                }
            }),
            ai,
            activity: cx.new(ActivityPage::new),
            settings: cx.new(|_| SettingsPage),
            page: if saved.place.is_some() {
                Page::Work
            } else {
                Page::Projects
            },
            board: cx.new(Board::new),
            work,
        });
        cx.set_global(Current {
            shell: shell.clone(),
            window: window.window_handle(),
        });
        shell
    }

    fn go(&mut self, to: Go, window: &mut Window, cx: &mut Context<Self>) {
        self.page = match &to {
            Go::Page(page) => *page,
            Go::Place(_) | Go::Database(_) | Go::Table { .. } | Go::Sql { .. } => Page::Work,
            Go::Activity(_) => Page::Activity,
        };
        let shown = self.page == Page::Ai;
        self.ai.update(cx, |ai, cx| ai.set_shown(shown, window, cx));
        let work = self.work.clone();
        work.update(cx, |work, cx| match to {
            Go::Page(_) => {}
            Go::Activity(database) => {
                self.activity.update(cx, |page, cx| page.show(database, cx));
            }
            Go::Place(place) => work.show_place(place, window, cx),
            Go::Database(id) => work.show_database(id, window, cx),
            Go::Table {
                database,
                table,
                view,
                showing,
            } => work.open_table(database, table, view, showing, window, cx),
            Go::Sql {
                database,
                title,
                sql,
            } => work.open_sql(database, title, sql, window, cx),
        });
        cx.notify();
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pages = [
            (
                Page::Projects,
                IconName::LayoutGrid,
                cx.say("프로젝트", "Projects"),
            ),
            (Page::Work, IconName::Database, cx.say("작업", "Work")),
            (Page::Ai, IconName::Bot, "AI"),
            (
                Page::Activity,
                IconName::RotateCcwClock,
                cx.say("기록", "Activity"),
            ),
        ];
        let mut nav = h_flex().gap_1();
        let asked = self.ai.read(cx).waiting(cx);
        for (page, icon, name) in pages {
            nav = nav.child(
                Button::new(("page", page as usize))
                    .ghost()
                    .small()
                    .icon(icon)
                    .label(name)
                    .when(page == Page::Ai && asked > 0, |this| {
                        this.child(waiting(asked, cx))
                    })
                    .selected(self.page == page)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go(Go::Page(page), window, cx);
                    })),
            );
        }
        TitleBar::new().child(
            h_flex()
                .w_full()
                .justify_between()
                .pr_2()
                .child(nav)
                .child(
                    Button::new("find")
                        .outline()
                        .small()
                        .icon(IconName::Search)
                        .label(cx.say("DB·테이블 찾기", "Find a database or table"))
                        .children(Kbd::binding_for_action(&Find, None, window))
                        .on_click(|_, window, cx| palette::open(window, cx)),
                )
                .child(
                    Button::new("settings")
                        .ghost()
                        .small()
                        .icon(IconName::Settings2)
                        .tooltip(cx.say("설정", "Settings"))
                        .selected(self.page == Page::Settings)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.go(Go::Page(Page::Settings), window, cx);
                        })),
                ),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            Page::Projects => self.board.clone().into_any_element(),
            Page::Work => self.work.clone().into_any_element(),
            Page::Ai => self.ai.clone().into_any_element(),
            Page::Activity => self.activity.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.title_bar(window, cx))
            .child(div().flex_1().min_h_0().child(page))
    }
}
