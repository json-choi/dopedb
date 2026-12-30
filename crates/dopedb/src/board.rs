//! Home: every project next to its four environments, so where a database belongs is
//! seen at a glance and an empty environment is as visible as a full one.

use dopedb_core::import::{self, Old};
use dopedb_core::model::{Database, Environment, Project};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    rems,
};

use crate::bring::Bring;
use crate::database_form::DatabaseForm;
use crate::forms::{Prompt, ask_removal};
use crate::look::{Reachable as _, empty, engine_mark, environment_dot, icon, page_title, tint};
use crate::services::Desk as _;
use crate::shell::{Go, go};

pub struct Board {
    /// Connections of an earlier version, looked for while there is no project.
    earlier: Vec<Old>,
    _library: Subscription,
}

impl Board {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let library = cx.library_entity();
        if cx.library().projects.is_empty() {
            let paths = cx.paths();
            let finding = cx.work(async move { import::find(&paths).await });
            cx.spawn(async move |this, cx| {
                let found = finding.await.unwrap_or_default();
                this.update(cx, |this, cx| {
                    this.earlier = found;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        Self {
            earlier: Vec::new(),
            _library: cx.observe(&library, |_, _, cx| cx.notify()),
        }
    }
}

pub fn add_project(window: &mut Window, cx: &mut App) {
    Prompt::open(
        cx.say("새 프로젝트", "New project"),
        cx.say("프로젝트 이름", "Project name"),
        "",
        cx.say("만들기", "Create"),
        |name, cx| {
            let core = cx.core();
            cx.work(async move { core.add_project(&name).await.map(|_| ()) })
        },
        window,
        cx,
    );
}

fn rename_project(project: &Project, window: &mut Window, cx: &mut App) {
    let id = project.id;
    Prompt::open(
        cx.say("프로젝트 이름 바꾸기", "Rename project"),
        cx.say("프로젝트 이름", "Project name"),
        &project.name,
        cx.say("바꾸기", "Rename"),
        move |name, cx| {
            let core = cx.core();
            cx.work(async move { core.rename_project(id, &name).await })
        },
        window,
        cx,
    );
}

fn remove_project(project: &Project, window: &mut Window, cx: &mut App) {
    let (id, name) = (project.id, &project.name);
    let databases = cx.library().databases.iter();
    let databases = databases.filter(|database| database.project_id == id);
    let count = databases.count();
    ask_removal(
        cx.say(
            format!("‘{name}’ 프로젝트를 지울까요?"),
            format!("Remove the project “{name}”?"),
        ),
        cx.say(
            format!(
                "이 앱에 저장된 DB 연결 {count}개와 비밀번호가 함께 지워집니다. 실제 DB와 데이터는 그대로입니다."
            ),
            format!(
                "Its {count} database connections and their passwords are removed from this app. The databases themselves stay as they are."
            ),
        ),
        cx.say("프로젝트 지우기", "Remove project"),
        move |cx| {
            let core = cx.core();
            cx.work(async move { core.remove_project(id).await })
        },
        window,
        cx,
    );
}

pub fn remove_database(database: &Database, window: &mut Window, cx: &mut App) {
    let id = database.id;
    let (name, environment) = (&database.name, database.environment.name(cx.lang()));
    ask_removal(
        cx.say(
            format!("{environment} ‘{name}’ 연결을 지울까요?"),
            format!("Remove the {environment} connection “{name}”?"),
        ),
        cx.say(
            "이 앱에 저장된 연결 정보와 비밀번호, 열어 둔 SQL이 지워집니다. 실제 DB와 데이터는 그대로입니다.",
            "The connection, its password and its open SQL are removed from this app. The database itself stays as it is.",
        ),
        cx.say("연결 지우기", "Remove connection"),
        move |cx| {
            let core = cx.core();
            cx.work(async move { core.remove_database(id).await })
        },
        window,
        cx,
    );
}

/// Everything that can be done with a database besides opening it.
pub fn database_menu(mut menu: PopupMenu, database: &Database, cx: &mut App) -> PopupMenu {
    let item = |label: &'static str, name: IconName| PopupMenuItem::new(label).icon(icon(name));
    menu = menu.item(
        item(cx.say("설정…", "Settings…"), IconName::Settings2).on_click({
            let database = database.clone();
            move |_, window, cx| DatabaseForm::edit(&database, window, cx)
        }),
    );
    for environment in Environment::ALL {
        if environment == database.environment {
            continue;
        }
        let name = environment.name(cx.lang());
        let label = cx.say(
            format!("{name} 환경에 비슷한 DB 추가…"),
            format!("Add a similar one to {name}…"),
        );
        let database = database.clone();
        menu = menu.item(
            PopupMenuItem::new(label)
                .icon(icon(IconName::Plus))
                .on_click(move |_, window, cx| {
                    DatabaseForm::add_like(&database, environment, window, cx);
                }),
        );
    }
    let database = database.clone();
    menu.separator().item(
        item(
            cx.say("연결 지우기…", "Remove connection…"),
            IconName::Trash,
        )
        .danger()
        .on_click(move |_, window, cx| remove_database(&database, window, cx)),
    )
}

/// The same menu for those who do not think of a right click. It shows on top of the end of
/// a row, its `group`, while the mouse is over it and when the keyboard gets to it.
pub fn database_menu_button(
    database: &Database,
    group: SharedString,
    cx: &App,
) -> impl IntoElement + use<> {
    let database = database.clone();
    let button = Button::new(("database-menu", database.id.0.as_u128() as u64))
        .outline()
        .xsmall()
        .icon(IconName::Ellipsis)
        .tooltip(cx.say("DB 메뉴", "Database menu"))
        .opacity(0.)
        .group_hover(group, |this| this.opacity(1.))
        .focus_visible(|this| this.opacity(1.))
        .dropdown_menu(move |menu, _, cx| database_menu(menu, &database, cx));
    h_flex()
        .absolute()
        .top_0()
        .bottom_0()
        .right_1()
        .child(button)
}

impl Board {
    fn head(&self, cx: &App) -> impl IntoElement + use<> {
        let mut head = h_flex().text_sm().font_weight(FontWeight::MEDIUM).child(
            div()
                .w(rems(14.))
                .flex_none()
                .px_3()
                .py_2()
                .text_color(cx.theme().muted_foreground)
                .child(cx.say("프로젝트", "Project")),
        );
        for environment in Environment::ALL {
            head = head.child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_l_1()
                    .border_color(cx.theme().border)
                    .text_color(tint(environment, cx).text)
                    .child(environment_dot(environment, cx))
                    .child(environment.name(cx.lang())),
            );
        }
        head
    }

    fn row(&self, project: &Project, cx: &App) -> impl IntoElement + use<> {
        let menu_project = project.clone();
        let mut row = h_flex()
            .items_stretch()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .w(rems(14.))
                    .flex_none()
                    .items_start()
                    .justify_between()
                    .gap_1()
                    .p_2()
                    .pl_3()
                    .child(
                        div()
                            .min_w_0()
                            .py_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(project.name.clone()),
                    )
                    .child(
                        Button::new(("project-menu", project.id.0.as_u128() as u64))
                            .ghost()
                            .small()
                            .icon(IconName::Ellipsis)
                            .tooltip(cx.say("프로젝트 메뉴", "Project menu"))
                            .dropdown_menu(move |menu, _, cx| {
                                let (rename, remove) = (menu_project.clone(), menu_project.clone());
                                menu.item(
                                    PopupMenuItem::new(cx.say("이름 바꾸기…", "Rename…"))
                                        .icon(icon(IconName::Pencil))
                                        .on_click(move |_, window, cx| {
                                            rename_project(&rename, window, cx);
                                        }),
                                )
                                .separator()
                                .item(
                                    PopupMenuItem::new(
                                        cx.say("프로젝트 지우기…", "Remove project…"),
                                    )
                                    .icon(icon(IconName::Trash))
                                    .danger()
                                    .on_click(
                                        move |_, window, cx| remove_project(&remove, window, cx),
                                    ),
                                )
                            }),
                    ),
            );
        for environment in Environment::ALL {
            row = row.child(self.cell(project, environment, cx));
        }
        row
    }

    fn cell(
        &self,
        project: &Project,
        environment: Environment,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let project_id = project.id;
        let databases: Vec<_> = cx.library().at(project_id, environment).cloned().collect();
        let is_empty = databases.is_empty();
        let label = cx.say("DB 추가", "Add database");
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .p_2()
            .border_l_1()
            .border_color(cx.theme().border)
            .children(databases.iter().map(|database| self.chip(database, cx)))
            .child(
                h_flex().child(
                    Button::new(SharedString::from(format!(
                        "add-database-{project_id}-{}",
                        environment.key()
                    )))
                    .ghost()
                    .small()
                    .text_color(cx.theme().muted_foreground)
                    .icon(IconName::Plus)
                    .when(is_empty, |this| this.label(label))
                    .when(!is_empty, |this| this.tooltip(label))
                    .on_click(move |_, window, cx| {
                        DatabaseForm::add(project_id, environment, window, cx);
                    }),
                ),
            )
    }

    fn chip(&self, database: &Database, cx: &App) -> impl IntoElement + use<> {
        let id = database.id;
        let menu_database = database.clone();
        let open_for_writes = database.environment.is_guarded() && !database.writes_locked;
        let group = SharedString::from(format!("database-{id}"));
        h_flex()
            .id(("database", id.0.as_u128() as u64))
            .group(group.clone())
            .relative()
            .role(Role::ListItem)
            .aria_label(format!(
                "{} · {}",
                database.name,
                database.environment.name(cx.lang())
            ))
            .reachable(cx)
            .test_support()
            .w_full()
            .gap_2()
            .px_1p5()
            .py_1()
            .rounded(cx.theme().radius)
            .hover(|this| this.bg(cx.theme().accent))
            .active(|this| this.bg(cx.theme().secondary_active))
            .child(engine_mark(database.engine(), cx))
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .truncate()
                    .child(database.name.clone()),
            )
            .when(open_for_writes, |this| {
                this.child(
                    icon(IconName::LockOpen)
                        .xsmall()
                        .text_color(tint(database.environment, cx).text),
                )
            })
            .child(database_menu_button(database, group, cx))
            .on_click(move |_, window, cx| go(Go::Database(id), window, cx))
            .context_menu(move |menu, _, cx| database_menu(menu, &menu_database, cx))
    }
}

impl Render for Board {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let projects = cx.library().projects.clone();
        if projects.is_empty() {
            return empty(
                IconName::Layers,
                cx.say(
                    "첫 프로젝트를 만들어 보세요",
                    "Create your first project",
                ),
                cx.say(
                    "프로젝트마다 개발·테스트·스테이징·운영 환경이 나뉘고,\nDB는 그중 한 곳에만 들어갑니다. 연결 정보는 이 컴퓨터에만 저장됩니다.",
                    "Every project has development, test, staging and production, and a database sits in exactly one of them. Connections stay on this computer.",
                ),
                cx,
            )
            .child(
                h_flex()
                    .pt_2()
                    .gap_2()
                    .when(!self.earlier.is_empty(), |this| {
                        let count = self.earlier.len();
                        let earlier = self.earlier.clone();
                        this.child(
                            Button::new("bring-first")
                                .outline()
                                .label(cx.say(
                                    format!("이전 버전의 연결 {count}개 가져오기…"),
                                    format!("Bring over {count} earlier connections…"),
                                ))
                                .on_click(move |_, window, cx| {
                                    Bring::open(earlier.clone(), window, cx);
                                }),
                        )
                    })
                    .child(
                        Button::new("first-project")
                            .primary()
                            .label(cx.say("프로젝트 만들기", "Create project"))
                            .on_click(|_, window, cx| add_project(window, cx)),
                    ),
            )
            .into_any_element();
        }
        v_flex()
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .p_6()
                    .gap_4()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(page_title(cx.say("프로젝트", "Projects")))
                            .child(
                                Button::new("new-project")
                                    .outline()
                                    .icon(IconName::Plus)
                                    .label(cx.say("새 프로젝트", "New project"))
                                    .on_click(|_, window, cx| add_project(window, cx)),
                            ),
                    )
                    .child(
                        v_flex()
                            .border_1()
                            .border_color(cx.theme().border)
                            .rounded(cx.theme().radius)
                            .child(self.head(cx))
                            .children(projects.iter().map(|project| self.row(project, cx))),
                    ),
            )
            .into_any_element()
    }
}
