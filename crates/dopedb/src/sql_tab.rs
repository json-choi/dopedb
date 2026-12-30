//! One tab of SQL: the editor, running what is in it, and what came back.

use std::time::{Duration, Instant};

use dopedb_core::app::{Agreed, Draft};
use dopedb_core::error::{Error, ErrorKind};
use dopedb_core::exec::{Outcome, ResultSet};
use dopedb_core::model::{Database, DatabaseId};
use dopedb_core::safety::policy::Confirm;
use dopedb_core::safety::{Dialect, Statement, statements};
use dopedb_core::store::SqlTab as Stored;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::input::{Editor, EditorState, InputEvent, RopeExt as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window, actions,
    div, relative,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::completion::Completions;
use crate::confirm::{ConfirmRun, unlock};
use crate::database_form::DatabaseForm;
use crate::export::export_csv;
use crate::forms::choice;
use crate::grid::Grid;
use crate::look::{
    duration, environment_tag, error_box, icon, rows, tint, watch_room, words_or_tip,
};
use crate::services::{Desk as _, on_new_lang};
use crate::shell::{Go, go, main_key};

actions!(dopedb, [Run, RunAll]);

const CONTEXT: &str = "SqlTab";

/// The keys that work while something in a SQL tab has the focus.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        main_key!("enter", Run, Some(CONTEXT)),
        main_key!("shift-enter", RunAll, Some(CONTEXT)),
    ]);
}

/// How long a pause in typing has to be before the tab is saved.
const SAVE_AFTER: Duration = Duration::from_millis(400);

pub struct SqlTab {
    pub id: Uuid,
    pub database: DatabaseId,
    /// Empty when the tab goes by its SQL.
    name: String,
    editor: Entity<EditorState>,
    completions: Completions,
    running: Option<Running>,
    results: Vec<Shown>,
    current: usize,
    problem: Option<Problem>,
    saving: Option<Task<()>>,
    _typed: Subscription,
    /// There is no room for the words on the buttons.
    narrow: bool,
    _news: Subscription,
    _library: Subscription,
    _lang: Subscription,
}

struct Running {
    since: Instant,
    stop: CancellationToken,
}

/// What one statement brought back.
struct Shown {
    label: SharedString,
    summary: SharedString,
    /// Only for statements that return rows, together with their SQL.
    rows: Option<(Entity<Grid>, SharedString)>,
}

struct Problem {
    error: Error,
    help: Option<Help>,
}

/// What gets a person past an error.
#[derive(Clone)]
enum Help {
    Unlock,
    Settings,
    /// The database says that this SQL writes, although it did not look like it.
    RunAsWrite(Piece),
}

/// The part of the editor that runs, and where it starts.
#[derive(Clone)]
struct Piece {
    sql: String,
    /// In bytes.
    start: usize,
}

impl SqlTab {
    pub fn new(stored: Stored, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dialect = dialect_of(stored.database_id, cx);
        let completions = Completions::new(dialect);
        let provider = completions.clone();
        let hint = |cx: &App| cx.say("SQL을 입력하세요", "Write SQL here");
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language("sql")
                .default_value(stored.sql)
                .placeholder(hint(cx));
            editor.lsp_mut().completion_provider = Some(std::rc::Rc::new(provider));
            editor
        });
        let (news, library) = (cx.news(), cx.library_entity());
        let this = Self {
            _library: cx.observe(&library, |this, _, cx| this.library_changed(cx)),
            _lang: on_new_lang(window, cx, move |this, window, cx| {
                this.editor.update(cx, |editor, cx| {
                    editor.set_placeholder(hint(cx), window, cx);
                });
            }),
            _typed: cx.subscribe_in(&editor, window, Self::typed),
            _news: cx.subscribe(&news, |this, _, event, cx| {
                if *event == dopedb_core::app::Event::Catalog(this.database) {
                    this.learn_tables(cx);
                }
            }),
            id: stored.id,
            database: stored.database_id,
            name: stored.title,
            editor,
            completions,
            narrow: false,
            running: None,
            results: Vec::new(),
            current: 0,
            problem: None,
            saving: None,
        };
        this.learn_tables(cx);
        this
    }

    fn library_changed(&mut self, cx: &mut Context<Self>) {
        let database = cx.library().database(self.database);
        let locked = database.is_none_or(|database| database.writes_locked);
        // Once writes are unlocked, the advice to unlock them is out of date.
        if !locked
            && let Some(problem) = &self.problem
            && matches!(problem.help, Some(Help::Unlock))
        {
            self.problem = None;
        }
        cx.notify();
    }

    /// Get the suggestions ready. Without a connection there are only keywords.
    fn learn_tables(&self, cx: &mut Context<Self>) {
        let Some(database) = cx.library().database(self.database).cloned() else {
            return;
        };
        let dialect = Dialect::from(database.engine());
        self.completions.use_catalog(dialect, None);
        let core = cx.core();
        let (id, reading) = (
            database.id,
            cx.work(async move { core.catalog(&database, false).await }),
        );
        cx.spawn(async move |this, cx| {
            if let Ok(catalog) = reading.await {
                this.update(cx, |this, _| {
                    if this.database == id {
                        this.completions.use_catalog(dialect, Some(catalog));
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn stored(&self, cx: &App) -> Stored {
        Stored {
            id: self.id,
            database_id: self.database,
            title: self.name.clone(),
            sql: self.editor.read(cx).value().to_string(),
        }
    }

    pub fn is_blank(&self, cx: &App) -> bool {
        self.editor.read(cx).value().trim().is_empty()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn rename(&mut self, name: String, cx: &mut Context<Self>) {
        self.name = name.trim().to_owned();
        self.save(cx);
        cx.notify();
    }

    /// Its own name, or else how its SQL begins.
    pub fn title(&self, cx: &App) -> SharedString {
        if !self.name.is_empty() {
            return self.name.clone().into();
        }
        let sql = self.editor.read(cx).value();
        let words: Vec<&str> = sql
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("--"))
            .flat_map(str::split_whitespace)
            .take(12)
            .collect();
        let words = words.join(" ");
        match words.char_indices().nth(28) {
            Some((end, _)) => format!("{}…", words[..end].trim_end()).into(),
            None if words.is_empty() => cx.say("새 SQL", "New SQL").into(),
            None => words.into(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// What the bar at the bottom says about this tab.
    pub fn status(&self, cx: &App) -> Option<SharedString> {
        if let Some(running) = &self.running {
            let time = duration(running.since.elapsed(), cx);
            return Some(
                cx.say(format!("실행 중 {time}"), format!("Running {time}"))
                    .into(),
            );
        }
        Some(self.results.get(self.current)?.summary.clone())
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.editor.focus_handle(cx).focus(window, cx);
    }

    fn typed(
        &mut self,
        editor: &Entity<EditorState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            editor.update(cx, |editor, _| {
                if let Some(marks) = editor.diagnostics_mut() {
                    marks.clear();
                }
            });
            self.save(cx);
            cx.notify();
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let saving = this.update(cx, |this, cx| {
                let (core, stored) = (cx.core(), this.stored(cx));
                cx.work(async move { core.store().save_sql_tab(&stored).await })
            });
            if let Ok(saving) = saving {
                saving.await.ok();
            }
        }));
    }

    // ---- Running -----------------------------------------------------------

    /// The selection, or else the statement the cursor is in, or else everything.
    fn piece(&self, all: bool, cx: &App) -> Piece {
        let editor = self.editor.read(cx);
        let text = editor.value();
        let selected = editor.selected_range();
        let range = if !selected.is_empty() && !all {
            selected
        } else if all {
            0..text.len()
        } else {
            let cursor = text[..editor.cursor()].chars().count();
            let found = statements(&text, dialect_of(self.database, cx));
            let before = found
                .iter()
                .rev()
                .find(|statement| statement.offset <= cursor);
            match before.or(found.first()) {
                Some(statement) => {
                    let start = byte_at(&text, statement.offset);
                    start..start + statement.sql.len()
                }
                None => 0..text.len(),
            }
        };
        // Positions in errors count from the first word.
        let sql = &text[range.clone()];
        Piece {
            sql: sql.trim().to_owned(),
            start: range.start + (sql.len() - sql.trim_start().len()),
        }
    }

    pub fn run(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let piece = self.piece(all, cx);
        self.prepare(piece, false, window, cx);
    }

    fn prepare(
        &mut self,
        piece: Piece,
        force_write: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running.is_some() || (piece.sql.is_empty() && self.is_blank(cx)) {
            return;
        }
        let (core, id, sql) = (cx.core(), self.database, piece.sql.clone());
        let checking = cx.work(async move { core.draft(id, &sql, force_write).await });
        cx.spawn_in(window, async move |this, cx| {
            let checked = checking.await;
            this.update_in(cx, |this, window, cx| match checked {
                Err(error) => {
                    this.results.clear();
                    this.fail(error, &piece, cx);
                }
                Ok(draft) if draft.plan.confirm == Confirm::None => {
                    this.start(draft, Agreed::Unasked, piece, window, cx);
                }
                Ok(draft) => {
                    let this = cx.entity().downgrade();
                    let asked = draft.clone();
                    window.defer(cx, move |window, cx| {
                        ConfirmRun::open(asked, window, cx, move |agreed, window, cx| {
                            this.update(cx, |this, cx| {
                                this.start(draft, agreed, piece, window, cx);
                            })
                            .ok();
                        });
                    });
                }
            })
            .ok();
        })
        .detach();
    }

    fn start(
        &mut self,
        draft: Draft,
        agreed: Agreed,
        piece: Piece,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running.is_some() {
            return;
        }
        let stop = CancellationToken::new();
        self.running = Some(Running {
            since: Instant::now(),
            stop: stop.clone(),
        });
        self.problem = None;
        cx.notify();
        let core = cx.core();
        let run = {
            let draft = draft.clone();
            cx.work(async move { core.run(&draft, &agreed, &stop).await })
        };
        cx.spawn_in(window, async move |this, cx| {
            let outcome = run.await.unwrap_or_else(|error| Outcome {
                error: Some(error),
                ..Outcome::default()
            });
            this.update_in(cx, |this, window, cx| {
                this.running = None;
                this.current = 0;
                this.results = outcome
                    .results
                    .into_iter()
                    .zip(&draft.statements)
                    .enumerate()
                    .map(|(index, (set, statement))| shown(index, set, statement, window, cx))
                    .collect();
                if let Some(error) = outcome.error {
                    this.fail(error, &piece, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        self.tick(cx);
    }

    /// Keep the time next to a running statement going.
    fn tick(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let running = this.update(cx, |this, cx| {
                    cx.notify();
                    this.running.is_some()
                });
                if !running.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    pub fn stop(&self) {
        if let Some(running) = &self.running {
            running.stop.cancel();
        }
    }

    /// Show an error, mark its place in the editor, and offer what would help.
    fn fail(&mut self, error: Error, piece: &Piece, cx: &mut Context<Self>) {
        if let Some(position) = error.position {
            let message = error.message(cx.lang()).to_owned();
            let at = piece.start + byte_at(&piece.sql, position.saturating_sub(1));
            self.editor.update(cx, |editor, cx| {
                let text = editor.text().clone();
                let whole = text.to_string();
                let at = at.min(whole.len());
                let word = whole[at..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .map(char::len_utf8)
                    .sum::<usize>();
                let next = whole[at..].chars().next().map_or(0, char::len_utf8);
                let range =
                    text.offset_to_position(at)..text.offset_to_position(at + word.max(next));
                if let Some(marks) = editor.diagnostics_mut() {
                    marks.push(
                        Diagnostic::new(range, message).with_severity(DiagnosticSeverity::Error),
                    );
                }
                cx.notify();
            });
        }
        let locked = cx
            .library()
            .database(self.database)
            .is_some_and(|database| database.writes_locked);
        let help = match error.kind {
            ErrorKind::NeedsWrite if locked => Some(Help::Unlock),
            ErrorKind::NeedsWrite => Some(Help::RunAsWrite(piece.clone())),
            ErrorKind::Locked => Some(Help::Unlock),
            ErrorKind::Login | ErrorKind::Connect => Some(Help::Settings),
            _ => None,
        };
        self.problem = Some(Problem { error, help });
        cx.notify();
    }

    fn help(&self, help: &Help, cx: &mut Context<Self>) -> Button {
        let label = match help {
            Help::Unlock => cx.say("쓰기 잠금 풀기…", "Unlock writes…"),
            Help::Settings => cx.say("연결 설정…", "Connection settings…"),
            Help::RunAsWrite(_) => cx.say("쓰기로 실행…", "Run as a write…"),
        };
        let help = help.clone();
        Button::new("help")
            .outline()
            .small()
            .label(label)
            .on_click(cx.listener(move |this, _, window, cx| {
                let Some(database) = cx.library().database(this.database).cloned() else {
                    return;
                };
                match help.clone() {
                    Help::Unlock => unlock(&database, window, cx),
                    Help::Settings => DatabaseForm::edit(&database, window, cx),
                    Help::RunAsWrite(piece) => this.prepare(piece, true, window, cx),
                }
            }))
    }

    fn format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialect = dialect_of(self.database, cx);
        self.editor.update(cx, |editor, cx| {
            let formatted = dopedb_core::sql::format(&editor.value(), dialect);
            // As one edit, so that undo brings the old text back.
            editor.replace_all(formatted, window, cx);
        });
    }

    /// Move the tab to another database of the same environment.
    fn use_database(&mut self, id: DatabaseId, cx: &mut Context<Self>) {
        if self.database == id || self.running.is_some() {
            return;
        }
        self.database = id;
        self.results.clear();
        self.problem = None;
        self.learn_tables(cx);
        self.save(cx);
        cx.notify();
    }

    // ---- Drawing -----------------------------------------------------------

    fn toolbar(&self, database: &Database, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let narrow = self.narrow;
        let run = if self.running.is_some() {
            Button::new("stop")
                .outline()
                .small()
                .icon(IconName::CircleStop)
                .label(cx.say("중지", "Stop"))
                .on_click(cx.listener(|this, _, _, _| this.stop()))
        } else {
            Button::new("run")
                .primary()
                .small()
                .icon(IconName::CirclePlay)
                .label(cx.say("실행", "Run"))
                .tooltip_with_action(
                    cx.say(
                        "선택한 부분이나 커서가 있는 문장을 실행합니다",
                        "Runs the selection, or the statement at the cursor",
                    ),
                    &Run,
                    Some(CONTEXT),
                )
                .on_click(cx.listener(|this, _, window, cx| this.run(false, window, cx)))
        };
        let (project, environment) = (database.project_id, database.environment);
        let here: Vec<(DatabaseId, SharedString)> = cx
            .library()
            .at(project, environment)
            .map(|database| (database.id, database.name.clone().into()))
            .collect();
        let this = cx.entity().downgrade();
        let others: Vec<Database> = cx
            .library()
            .databases
            .iter()
            .filter(|other| other.project_id == project && other.environment != environment)
            .cloned()
            .collect();
        let editor = self.editor.downgrade();
        let name = self.name.clone();
        h_flex()
            .flex_none()
            .relative()
            .h_10()
            .px_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(watch_room(780., cx.weak_entity(), |this| &mut this.narrow))
            .child(run)
            .child(environment_tag(environment, cx))
            .child(if here.len() > 1 {
                choice(
                    "tab-database",
                    here,
                    Some(&database.id),
                    "",
                    move |id, _, cx| {
                        this.update(cx, |this, cx| this.use_database(*id, cx)).ok();
                    },
                )
                .into_any_element()
            } else {
                div()
                    .text_sm()
                    .child(database.name.clone())
                    .into_any_element()
            })
            .children(lock_button(database, cx))
            .child(div().flex_1())
            .child(
                Button::new("format")
                    .ghost()
                    .small()
                    .icon(IconName::TextAlignStart)
                    .map(|this| words_or_tip(this, cx.say("서식", "Format"), narrow))
                    .on_click(cx.listener(|this, _, window, cx| this.format(window, cx))),
            )
            .child(
                Button::new("history")
                    .ghost()
                    .small()
                    .icon(IconName::RotateCcwClock)
                    .map(|this| words_or_tip(this, cx.say("기록", "History"), narrow))
                    .on_click({
                        let id = database.id;
                        move |_, window, cx| go(Go::Activity(Some(id)), window, cx)
                    }),
            )
            .child(
                Button::new("elsewhere")
                    .ghost()
                    .small()
                    .icon(IconName::Layers)
                    .map(|this| {
                        let words = cx.say("다른 환경에서 열기", "Open elsewhere");
                        words_or_tip(this, words, narrow)
                    })
                    .dropdown_caret(!narrow)
                    .disabled(others.is_empty())
                    .dropdown_menu(move |mut menu, _, cx| {
                        for other in &others {
                            let (id, editor, name) = (other.id, editor.clone(), name.clone());
                            let place = other.environment.name(cx.lang());
                            let label = format!("{place} · {}", other.name);
                            menu = menu.item(PopupMenuItem::new(label).on_click(
                                move |_, window, cx| {
                                    let Some(editor) = editor.upgrade() else {
                                        return;
                                    };
                                    let to = Go::Sql {
                                        database: id,
                                        title: name.clone(),
                                        sql: editor.read(cx).value().to_string(),
                                    };
                                    go(to, window, cx);
                                },
                            ));
                        }
                        menu
                    }),
            )
    }

    fn results(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut area = v_flex().size_full();
        if let Some(running) = &self.running
            && running.since.elapsed() > Duration::from_millis(400)
        {
            let time = duration(running.since.elapsed(), cx);
            return area
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(Spinner::new())
                .child(cx.say(format!("실행 중 {time}"), format!("Running {time}")))
                .into_any_element();
        }
        if let Some(problem) = &self.problem {
            area = area.child(
                div().flex_none().p_2().child(
                    error_box(&problem.error, cx)
                        .children(problem.help.as_ref().map(|help| self.help(help, cx))),
                ),
            );
        }
        let Some(shown) = self.results.get(self.current) else {
            return area
                .when(self.problem.is_none(), |this| {
                    this.child(
                        div()
                            .p_3()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(cx.say(
                                "실행하면 결과가 여기에 나옵니다.",
                                "Results show up here once you run the SQL.",
                            )),
                    )
                })
                .into_any_element();
        };
        let bar = h_flex()
            .flex_none()
            .h_8()
            .px_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .map(|this| {
                if self.results.len() == 1 {
                    return this.child(div().px_2().text_sm().child(shown.summary.clone()));
                }
                this.child(
                    TabBar::new("results")
                        .underline()
                        .small()
                        .menu(true)
                        .selected_index(self.current)
                        .on_click(cx.listener(|this, index: &usize, _, cx| {
                            this.current = *index;
                            cx.notify();
                        }))
                        .children(
                            self.results
                                .iter()
                                .map(|shown| Tab::new().label(shown.label.clone())),
                        ),
                )
            })
            .child(div().flex_1())
            .when_some(shown.rows.as_ref(), |this, (_, sql)| {
                let (id, sql) = (self.database, sql.clone());
                this.child(
                    Button::new("save-csv")
                        .ghost()
                        .small()
                        .icon(IconName::Download)
                        .label("CSV")
                        .tooltip(cx.say("모든 행을 CSV 파일로 저장", "Save every row as CSV"))
                        .on_click(move |_, window, cx| {
                            export_csv(id, sql.to_string(), "query", window, cx);
                        }),
                )
                .child(Grid::details_button(cx))
            });
        area.child(bar)
            .child(match &shown.rows {
                Some((grid, _)) => div().flex_1().min_h_0().child(grid.clone()),
                // A single result already said it all in the bar.
                None if self.results.len() == 1 => div(),
                None => div()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(shown.summary.clone()),
            })
            .into_any_element()
    }
}

impl Render for SqlTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(database) = cx.library().database(self.database).cloned() else {
            return div().into_any_element();
        };
        v_flex()
            .size_full()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Run, window, cx| this.run(false, window, cx)))
            .on_action(cx.listener(|this, _: &RunAll, window, cx| this.run(true, window, cx)))
            .child(self.toolbar(&database, cx))
            .child(
                div().flex_1().min_h_0().child(
                    v_resizable("sql")
                        .child(
                            resizable_panel().child(
                                div().size_full().child(
                                    Editor::new(&self.editor)
                                        .bordered(false)
                                        .h(relative(1.))
                                        .aria_label(cx.say("SQL 편집기", "SQL editor")),
                                ),
                            ),
                        )
                        .child(resizable_panel().child(self.results(cx))),
                ),
            )
            .into_any_element()
    }
}

/// Whether writes are locked, and the way to change that. Only environments that
/// need the care show it.
pub fn lock_button(database: &Database, cx: &App) -> Option<impl IntoElement + use<>> {
    if !database.environment.is_guarded() {
        return None;
    }
    let locked = database.writes_locked;
    let database = database.clone();
    Some(
        Button::new("write-lock")
            .ghost()
            .small()
            .icon(if locked {
                IconName::Lock
            } else {
                IconName::LockOpen
            })
            .label(if locked {
                cx.say("쓰기 잠김", "Writes locked")
            } else {
                cx.say("쓰기 열림", "Writes open")
            })
            .when(!locked, |this| {
                this.text_color(tint(database.environment, cx).text)
            })
            .when(locked, |this| this.text_color(cx.theme().muted_foreground))
            .tooltip(if locked {
                cx.say("눌러서 쓰기 잠금 풀기", "Click to unlock writes")
            } else {
                cx.say("눌러서 바로 잠그기", "Click to lock writes")
            })
            .on_click(move |_, window, cx| {
                if locked {
                    unlock(&database, window, cx);
                } else {
                    let (core, id) = (cx.core(), database.id);
                    let locking = cx.work(async move { core.set_writes_locked(id, true).await });
                    crate::forms::report(locking, window, cx);
                }
            }),
    )
}

fn dialect_of(id: DatabaseId, cx: &App) -> Dialect {
    let database = cx.library().database(id);
    database.map_or(Dialect::Postgres, |database| database.engine().into())
}

/// The byte where the character with this number starts.
fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(at, _)| at)
}

fn shown(
    index: usize,
    set: ResultSet,
    statement: &Statement,
    window: &mut Window,
    cx: &mut Context<SqlTab>,
) -> Shown {
    let time = duration(set.duration, cx);
    let summary = match set.affected {
        Some(number) => {
            let rows = rows(number, cx);
            cx.say(
                format!("{rows} 바뀜 · {time}"),
                format!("{rows} changed · {time}"),
            )
        }
        None if set.columns.is_empty() => {
            cx.say(format!("완료 · {time}"), format!("Done · {time}"))
        }
        None => {
            let rows = rows(set.rows.len() as u64, cx);
            if set.truncated {
                cx.say(
                    format!("처음 {rows} · {time}"),
                    format!("First {rows} · {time}"),
                )
            } else {
                format!("{rows} · {time}")
            }
        }
    };
    Shown {
        label: format!("{} {}", index + 1, statement.verb).into(),
        summary: summary.into(),
        rows: (!set.columns.is_empty()).then(|| {
            let grid = cx.new(|cx| Grid::new(set, None, window, cx));
            (grid, statement.sql.clone().into())
        }),
    }
}

/// The icon of SQL tabs, in the tab bar and in lists.
pub fn sql_icon() -> gpui_kit::component::Icon {
    icon(IconName::FileCode)
}
