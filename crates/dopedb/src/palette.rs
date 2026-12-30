//! Getting to a database, a table or a command by typing a few letters of it.

use dopedb_core::browse::View;
use dopedb_core::catalog::Kind;
use dopedb_core::model::Environment;
use gpui_kit::assets::IconName;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, px, rems,
};

use crate::board;
use crate::look::{environment_tag, icon};
use crate::services::Desk as _;
use crate::shell::{Go, Page, go};
use crate::table_tab::Showing;

/// How many of one kind are offered. Typing more letters finds the rest.
const OFFERED: usize = 12;

pub struct Palette {
    state: Entity<CommandState>,
    query: String,
}

#[derive(Clone)]
struct Entry {
    icon: IconName,
    name: SharedString,
    /// Where it belongs.
    place: SharedString,
    environment: Option<Environment>,
    leads: Leads,
}

#[derive(Clone)]
enum Leads {
    To(Go),
    NewProject,
}

pub fn open(window: &mut Window, cx: &mut App) {
    let palette = cx.new(|cx| Palette {
        state: cx.new(|cx| CommandState::new(window, cx)),
        query: String::new(),
    });
    let state = palette.read(cx).state.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .close_button(false)
            .p_0()
            .w(px(600.))
            .child(palette.clone())
    });
    window.defer(cx, move |window, cx| {
        state.update(cx, |state, cx| state.focus(window, cx));
    });
}

impl Palette {
    /// Databases, tables and commands that match, best first.
    fn found(&self, cx: &App) -> [Vec<Entry>; 3] {
        let words: Vec<String> = self
            .query
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let best = |entries: Vec<Entry>| -> Vec<Entry> {
            let mut ranked: Vec<_> = entries
                .into_iter()
                .filter_map(|entry| Some((rank(&entry, &words, cx)?, entry)))
                .collect();
            // Of two that match equally well, the shorter name is the closer one.
            ranked.sort_by_key(|(rank, entry)| (*rank, entry.name.len()));
            ranked
                .into_iter()
                .map(|(_, entry)| entry)
                .take(OFFERED)
                .collect()
        };
        [best(databases(cx)), best(tables(cx)), best(commands(cx))]
    }
}

/// Lower is better, `None` is no match. Every word has to be somewhere.
fn rank(entry: &Entry, words: &[String], cx: &App) -> Option<usize> {
    let name = entry.name.to_lowercase();
    let environment = entry.environment.map_or("", |kind| kind.name(cx.lang()));
    let around = format!("{} {environment}", entry.place).to_lowercase();
    let mut rank = 0;
    for word in words {
        rank += match name.find(word.as_str()) {
            Some(_) if name == *word => 0,
            Some(0) => 1,
            Some(_) => 2,
            None if around.contains(word.as_str()) => 3,
            None => return None,
        };
    }
    Some(rank)
}

fn databases(cx: &App) -> Vec<Entry> {
    let library = cx.library();
    let entry = |database: &dopedb_core::model::Database| Entry {
        icon: IconName::Database,
        name: database.name.clone().into(),
        place: library
            .project(database.project_id)
            .map(|project| project.name.clone())
            .unwrap_or_default()
            .into(),
        environment: Some(database.environment),
        leads: Leads::To(Go::Database(database.id)),
    };
    library.databases.iter().map(entry).collect()
}

/// The tables of every database that was opened since the app started.
fn tables(cx: &App) -> Vec<Entry> {
    let (core, library) = (cx.core(), cx.library());
    let mut entries = Vec::new();
    for database in &library.databases {
        let Some(catalog) = core.known_catalog(database.id) else {
            continue;
        };
        let project = library.project(database.project_id);
        let project = project.map_or("", |project| project.name.as_str());
        let place: SharedString = format!("{project} · {}", database.name).into();
        entries.extend(catalog.outline.tables.iter().map(|table| Entry {
            icon: match table.kind {
                Kind::View | Kind::MaterializedView => IconName::Eye,
                Kind::Table | Kind::ForeignTable => IconName::Table2,
            },
            name: table.name.to_string().into(),
            place: place.clone(),
            environment: Some(database.environment),
            leads: Leads::To(Go::Table {
                database: database.id,
                table: table.name.clone(),
                view: View::default(),
                showing: Showing::Rows,
            }),
        }));
    }
    entries
}

fn commands(cx: &App) -> Vec<Entry> {
    let entry = |icon, name: &'static str, leads| Entry {
        icon,
        name: name.into(),
        place: SharedString::default(),
        environment: None,
        leads,
    };
    let page = |page| Leads::To(Go::Page(page));
    vec![
        entry(
            IconName::LayoutGrid,
            cx.say("프로젝트", "Projects"),
            page(Page::Projects),
        ),
        entry(IconName::Database, cx.say("작업", "Work"), page(Page::Work)),
        entry(IconName::Bot, cx.say("내 AI", "My AI"), page(Page::Ai)),
        entry(
            IconName::RotateCcwClock,
            cx.say("기록", "Activity"),
            Leads::To(Go::Activity(None)),
        ),
        entry(
            IconName::Settings2,
            cx.say("설정", "Settings"),
            page(Page::Settings),
        ),
        entry(
            IconName::Plus,
            cx.say("새 프로젝트…", "New project…"),
            Leads::NewProject,
        ),
    ]
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let found = self.found(cx);
        let names = [
            "DB",
            cx.say("테이블", "Tables"),
            cx.say("이동·명령", "Go to"),
        ];
        let palette = cx.entity();
        let mut command = Command::new(&self.state)
            .large()
            .bordered(false)
            // Ranked here: a database list can be long, and the closest should be first.
            .filterable(false)
            .placeholder(cx.say(
                "DB, 테이블, 프로젝트, 환경 이름으로 찾기",
                "Find by database, table, project or environment",
            ))
            .max_h(rems(24.))
            .empty(|_, _, cx| {
                div()
                    .py_6()
                    .text_center()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(cx.say(
                        "맞는 것이 없습니다. 테이블은 한 번 연 DB의 것만 찾습니다.",
                        "Nothing matches. Tables are found in databases you opened once.",
                    ))
            })
            .on_query(move |query, _, cx| {
                palette.update(cx, |this, cx| {
                    query.clone_into(&mut this.query);
                    cx.notify();
                });
            });
        let mut groups = Vec::new();
        for (name, entries) in names.into_iter().zip(found) {
            if entries.is_empty() {
                continue;
            }
            let items = entries.iter().map(|entry| {
                let entry = entry.clone();
                CommandItem::new()
                    .label(entry.name.clone())
                    .child(move |_, cx| row(&entry, cx))
            });
            command = command.group(CommandGroup::new().label(name).items(items));
            groups.push(entries);
        }
        command.on_confirm(move |index: IndexPath, window, cx| {
            let entry = groups
                .get(index.section)
                .and_then(|group| group.get(index.row));
            let Some(entry) = entry.cloned() else { return };
            window.close_dialog(cx);
            match entry.leads {
                Leads::To(to) => go(to, window, cx),
                Leads::NewProject => window.defer(cx, board::add_project),
            }
        })
    }
}

fn row(entry: &Entry, cx: &App) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .w_full()
        .gap_2()
        .text_sm()
        .child(icon(entry.icon).flex_none().text_color(muted))
        .child(
            div()
                .flex_none()
                .max_w(rems(20.))
                .truncate()
                .child(entry.name.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(muted)
                .child(entry.place.clone()),
        )
        .children(entry.environment.map(|kind| environment_tag(kind, cx)))
}
