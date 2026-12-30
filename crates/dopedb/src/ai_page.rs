//! The person's own AI tools: what they ask for right now, how to connect them, and
//! what each folder and each database lets them do.

use dopedb_core::ai::tools::{self, Tool, ToolState};
use dopedb_core::ai::{Decision, Place, Reach, RequestState, Session};
use dopedb_core::app::Event;
use dopedb_core::error::Error;
use dopedb_core::model::AiAccess;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, rems,
};

use crate::approvals::{AllowForm, AskCard, RequestCard};
use crate::forms::{choice_in, report};
use crate::look::{
    environment_tag, error_box, folder, icon, listing, note, page_title, section_title,
    short_folder,
};
use crate::services::Desk as _;
use crate::shell::{Go, Page, go};

pub struct AiPage {
    asks: Vec<Entity<AskCard>>,
    requests: Vec<Entity<RequestCard>>,
    sessions: Vec<Session>,
    decisions: Vec<Decision>,
    tools: Vec<Row>,
    /// Whether the person is looking at this page.
    shown: bool,
    _news: Subscription,
    _library: Subscription,
}

/// An AI tool with a command to add DopeDB to it.
struct Row {
    tool: Tool,
    /// `None` while it is being asked.
    state: Option<ToolState>,
    error: Option<Error>,
}

/// The toast about what waits. There is one, however many wait.
struct Waiting;

impl AiPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (news, library) = (cx.news(), cx.library_entity());
        // The window cannot show a toast before it is there.
        cx.defer_in(window, |this, window, cx| this.read(window, cx));
        Self {
            asks: Vec::new(),
            requests: Vec::new(),
            sessions: Vec::new(),
            decisions: Vec::new(),
            tools: Vec::new(),
            shown: false,
            _news: cx.subscribe_in(&news, window, |this, _, event, window, cx| {
                if *event == Event::Ai {
                    this.read(window, cx);
                }
            }),
            _library: cx.observe(&library, |_, _, cx| cx.notify()),
        }
    }

    /// How many things wait for the person.
    pub fn waiting(&self, cx: &App) -> usize {
        let is_waiting =
            |card: &&Entity<RequestCard>| card.read(cx).request().state == RequestState::Waiting;
        self.asks.len() + self.requests.iter().filter(is_waiting).count()
    }

    /// The person opened this page, or left it.
    pub fn set_shown(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        if !shown {
            return;
        }
        window.remove_notification::<Waiting>(cx);
        if self.tools.is_empty() {
            for tool in Tool::ALL {
                self.tools.push(Row {
                    tool,
                    state: None,
                    error: None,
                });
                self.run(tool, async move || Ok(()), cx);
            }
        }
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ai = cx.ai();
        self.sessions = ai.sessions();

        let mut news = None;
        let mut asks = Vec::new();
        for ask in ai.asks() {
            let known = self.asks.iter().find(|card| card.read(cx).id() == ask.id);
            asks.push(known.cloned().unwrap_or_else(|| {
                let title = format!(
                    "{} · {}",
                    ask.place.client_name(),
                    cx.say("DB 접근 요청", "database access request")
                );
                news = Some((title, folder(&ask.place.folder)));
                cx.new(|cx| AskCard::new(ask, cx))
            }));
        }
        self.asks = asks;

        let mut requests = Vec::new();
        for request in ai.requests() {
            let known = self
                .requests
                .iter()
                .find(|card| card.read(cx).request().id == request.id);
            requests.push(match known {
                Some(card) => {
                    card.update(cx, |card, cx| card.set(request, cx));
                    card.clone()
                }
                None => {
                    let title = format!(
                        "{} · {}",
                        request.place.client_name(),
                        cx.say("쓰기 승인 요청", "write request")
                    );
                    let environment = request.database.environment.name(cx.lang());
                    let database = &request.database.name;
                    let place = format!("{} · {environment} · {database}", request.project);
                    news = Some((title, place));
                    cx.new(|cx| RequestCard::new(request, window, cx))
                }
            });
        }
        self.requests = requests;

        if self.waiting(cx) == 0 {
            window.remove_notification::<Waiting>(cx);
        } else if let Some((title, text)) = news {
            self.tell(title, text, window, cx);
        }

        let decisions = cx.work(async move { ai.decisions().await });
        cx.spawn(async move |this, cx| {
            let decisions = decisions.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                this.decisions = decisions;
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Say that something waits, where the person will notice it.
    fn tell(&self, title: String, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let active = window.is_window_active();
        if active && self.shown {
            return;
        }
        let look = cx.say("보기", "Review");
        let toast = Notification::info(text)
            .title(title)
            .id::<Waiting>()
            .on_click(|_, window, cx| go(Go::Page(Page::Ai), window, cx))
            .action(move |_, _, cx| {
                Button::new("review")
                    .primary()
                    .small()
                    .label(look)
                    .on_click(cx.listener(|toast, _, window, cx| {
                        toast.dismiss(window, cx);
                        go(Go::Page(Page::Ai), window, cx);
                    }))
            });
        if active {
            window.push_notification(toast, cx);
            return;
        }
        window.request_attention();
        window.push_notification(
            if self.shown {
                toast.system()
            } else {
                toast.in_app_and_system()
            },
            cx,
        );
    }

    /// Do something with a tool, then ask it where it stands.
    fn run<F>(&mut self, tool: Tool, change: impl FnOnce() -> F, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<(), Error>> + Send + 'static,
    {
        if let Some(row) = self.tools.iter_mut().find(|row| row.tool == tool) {
            row.state = None;
            row.error = None;
        }
        let change = change();
        let asking = cx.work(async move {
            let error = change.await.err();
            (tool.state(&tools::command_line()).await, error)
        });
        cx.spawn(async move |this, cx| {
            let (state, error) = asking.await;
            this.update(cx, |this, cx| {
                if let Some(row) = this.tools.iter_mut().find(|row| row.tool == tool) {
                    row.state = Some(state);
                    row.error = error;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn connect(&self, cx: &mut Context<Self>) -> Div {
        let mut rows = v_flex()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_sm();
        for row in &self.tools {
            rows = rows.child(self.tool(row, cx));
        }
        let settings = tools::settings(&tools::command_line());
        rows.child(
            line(cx)
                .child(
                    v_flex()
                        .flex_1()
                        .child(cx.say("그 밖의 MCP 도구", "Any other MCP tool"))
                        .child(note(
                            cx.say(
                                "MCP 서버 목록을 JSON으로 받는 도구라면 이 설정을 붙여넣으세요.",
                                "Paste these settings into any tool that takes its MCP servers as JSON.",
                            ),
                            cx,
                        )),
                )
                .child(cx.say("설정 복사", "Copy settings"))
                .child(Clipboard::new("copy-settings").value(settings)),
        )
    }

    fn tool(&self, row: &Row, cx: &mut Context<Self>) -> Div {
        let tool = row.tool;
        let muted = cx.theme().muted_foreground;
        let about = match row.state {
            Some(ToolState::Connected) => cx.say(
                "연결됨. 새로 여는 세션부터 DopeDB를 쓸 수 있습니다.",
                "Connected. Sessions you open from now on can use DopeDB.",
            ),
            Some(ToolState::Available) => cx.say(
                "연결하면 이 도구의 사용자 설정에 DopeDB가 MCP 서버로 추가됩니다.",
                "Connecting adds DopeDB to this tool's user settings as an MCP server.",
            ),
            Some(ToolState::NotFound) => cx.say(
                "이 컴퓨터에서 찾지 못했습니다.",
                "Not found on this computer.",
            ),
            None => cx.say("확인 중…", "Checking…"),
        };
        let mut answer = h_flex().flex_none().gap_2();
        match row.state {
            None => answer = answer.child(Spinner::new().small()),
            Some(ToolState::NotFound) => {}
            Some(ToolState::Available) => {
                answer = answer
                    .child(
                        Clipboard::new(("copy-command", tool as usize))
                            .value(tool.command(&tools::command_line()))
                            .tooltip(cx.say("터미널 명령 복사", "Copy the terminal command")),
                    )
                    .child(
                        Button::new(("connect", tool as usize))
                            .outline()
                            .small()
                            .label(cx.say("연결", "Connect"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let connect =
                                    async move || tool.connect(&tools::command_line()).await;
                                this.run(tool, connect, cx);
                            })),
                    );
            }
            Some(ToolState::Connected) => {
                answer = answer.child(icon(IconName::Check).text_color(muted)).child(
                    Button::new(("disconnect", tool as usize))
                        .ghost()
                        .small()
                        .label(cx.say("연결 해제", "Remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run(tool, async move || tool.disconnect().await, cx);
                        })),
                );
            }
        }
        line(cx).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_4()
                        .child(
                            v_flex()
                                .min_w_0()
                                .child(div().font_weight(FontWeight::MEDIUM).child(tool.name()))
                                .child(note(about, cx)),
                        )
                        .child(answer),
                )
                .children(row.error.as_ref().map(|error| error_box(error, cx))),
        )
    }

    /// Every folder that is connected right now or was decided about.
    fn folders(&self, cx: &mut Context<Self>) -> Option<Div> {
        let mut places: Vec<Place> = self
            .decisions
            .iter()
            .map(|decision| decision.place.clone())
            .collect();
        for session in &self.sessions {
            if !places.contains(&session.place) {
                places.push(session.place.clone());
            }
        }
        if places.is_empty() {
            return None;
        }
        let rows: Vec<_> = places
            .iter()
            .enumerate()
            .map(|(index, place)| self.folder(index, place, cx))
            .collect();
        Some(listing(
            &[
                (cx.say("AI 도구", "AI tool"), Some(rems(10.))),
                (cx.say("폴더", "Folder"), None),
                (cx.say("열어 준 범위", "May use"), Some(rems(20.))),
                (cx.say("지금", "Now"), Some(rems(8.))),
                ("", Some(rems(3.))),
            ],
            rows,
            cx,
        ))
    }

    fn folder(&self, index: usize, place: &Place, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let own = self.decisions.iter().find(|known| known.place == *place);
        // A decision about a folder also holds for the folders in it.
        let covering = self
            .decisions
            .iter()
            .filter(|known| known.place.covers(place))
            .max_by_key(|known| known.place.folder.len());
        let quiet = |text: &str| div().text_color(muted).child(text.to_owned());
        let may = match covering {
            None => quiet(cx.say("처음 쓸 때 묻습니다", "Asks on first use")),
            Some(Decision { reach: None, .. }) => {
                quiet(cx.say("거절함 (앱을 끌 때까지)", "Declined until DopeDB closes"))
            }
            Some(Decision {
                reach: Some(reach),
                always,
                ..
            }) => {
                let project = cx.library().project(reach.project_id);
                let project = project
                    .map(|project| project.name.clone())
                    .unwrap_or_default();
                let tags = reach.environments.iter();
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(div().mr_1().child(project))
                    .children(tags.map(|environment| environment_tag(*environment, cx)))
                    .when(!always, |this| {
                        this.child(quiet(cx.say("앱을 끌 때까지", "until DopeDB closes")))
                    })
            }
        };
        let sessions: Vec<u64> = self
            .sessions
            .iter()
            .filter(|session| session.place == *place)
            .map(|session| session.id)
            .collect();
        let asks = |card: &Entity<AskCard>| card.read(cx).place() == place;
        let running = |session: &Session| session.place == *place && session.running > 0;
        let now = if sessions.is_empty() {
            quiet("—")
        } else if self.asks.iter().any(asks) {
            div().child(cx.say("답을 기다림", "Waiting for you"))
        } else if self.sessions.iter().any(running) {
            div().child(cx.say("실행 중", "Running"))
        } else {
            div().child(cx.say("연결됨", "Connected"))
        };
        let change = own.and_then(|own| Some((own.reach.clone()?, own.always)));
        let forget = own.is_some();
        let menu_place = place.clone();
        let menu = Button::new(("place-menu", index))
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .tooltip(cx.say("폴더 메뉴", "Folder menu"))
            .dropdown_menu(move |mut menu, _, cx| {
                if let Some((reach, always)) = change.clone() {
                    menu = menu.item(change_item(menu_place.clone(), reach, always, cx));
                }
                if forget {
                    let place = menu_place.clone();
                    let label = cx.say(
                        "결정 지우기 (다음에 다시 물음)",
                        "Forget (asks again next time)",
                    );
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let (ai, place) = (cx.ai(), place.clone());
                        report(cx.work(async move { ai.forget(&place).await }), window, cx);
                    }));
                }
                if !sessions.is_empty() {
                    let sessions = sessions.clone();
                    let label = cx.say("지금 연결 끊기", "Disconnect now");
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let (ai, sessions) = (cx.ai(), sessions.clone());
                        cx.work(async move {
                            for session in sessions {
                                ai.disconnect(session);
                            }
                        })
                        .detach();
                    }));
                }
                menu
            });
        vec![
            div()
                .truncate()
                .child(place.client_name().to_owned())
                .into_any_element(),
            if place.folder.is_empty() {
                quiet(cx.say("폴더 없음", "No folder")).into_any_element()
            } else {
                div()
                    .truncate()
                    .child(short_folder(&place.folder))
                    .into_any_element()
            },
            may.into_any_element(),
            now.into_any_element(),
            menu.into_any_element(),
        ]
    }

    fn databases(&self, cx: &mut Context<Self>) -> Option<Div> {
        let library = cx.library();
        let mut rows = Vec::new();
        for project in &library.projects {
            let databases = library.databases.iter();
            let mut databases: Vec<_> = databases
                .filter(|database| database.project_id == project.id)
                .collect();
            databases.sort_by_key(|database| database.environment);
            for (index, database) in databases.into_iter().enumerate() {
                let id = database.id;
                let access = AiAccess::ALL
                    .into_iter()
                    .map(|access| (access, access.name(cx.lang()).into()))
                    .collect();
                let locked =
                    database.writes_locked && database.ai_access == AiAccess::ReadAndRequestWrites;
                rows.push(vec![
                    div()
                        .truncate()
                        // The name once per project reads as a group.
                        .when(index == 0, |this| this.child(project.name.clone()))
                        .into_any_element(),
                    environment_tag(database.environment, cx).into_any_element(),
                    div()
                        .truncate()
                        .child(database.name.clone())
                        .into_any_element(),
                    h_flex()
                        .gap_2()
                        .child(choice_in(
                            Button::new(("ai-access", id.0.as_u128() as u64)).small(),
                            access,
                            Some(&database.ai_access),
                            "",
                            move |access, window, cx| {
                                let (core, access) = (cx.core(), *access);
                                let saving =
                                    cx.work(async move { core.set_ai_access(id, access).await });
                                report(saving, window, cx);
                            },
                        ))
                        .when(locked, |this| {
                            this.child(note(cx.say("쓰기 잠김", "Writes locked"), cx))
                        })
                        .into_any_element(),
                ]);
            }
        }
        if rows.is_empty() {
            return None;
        }
        Some(listing(
            &[
                (cx.say("프로젝트", "Project"), Some(rems(12.))),
                (cx.say("환경", "Environment"), Some(rems(7.))),
                ("DB", None),
                (cx.say("AI가 할 수 있는 일", "AI may"), Some(rems(20.))),
            ],
            rows,
            cx,
        ))
    }
}

fn change_item(place: Place, reach: Reach, always: bool, cx: &App) -> PopupMenuItem {
    PopupMenuItem::new(cx.say("범위 바꾸기…", "Change what it may use…"))
        .on_click(move |_, window, cx| AllowForm::open(place.clone(), &reach, always, window, cx))
}

/// One line of the list of tools.
fn line(cx: &App) -> Div {
    h_flex()
        .gap_2()
        .px_2()
        .py_2()
        .border_t_1()
        .border_color(cx.theme().border)
}

impl Render for AiPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let waiting = !self.asks.is_empty() || !self.requests.is_empty();
        let section = |title: &'static str, about: &'static str, content: Div, cx: &App| {
            v_flex()
                .gap_2()
                .child(section_title(title))
                .child(note(about, cx))
                .child(content)
        };
        v_flex().size_full().overflow_y_scrollbar().child(
            v_flex()
                .p_6()
                .gap_8()
                .max_w(rems(64.))
                .child(
                    v_flex()
                        .gap_1()
                        .child(page_title(cx.say("내 AI", "My AI")))
                        .child(note(
                            cx.say(
                                "쓰던 AI 도구가 이 앱을 거쳐 DB를 조회합니다. 주소·사용자·비밀번호는 AI에게 알려 주지 않고, 데이터를 바꾸는 SQL은 매번 여기서 승인을 받습니다.",
                                "The AI tools you already use reach databases through this app. It never tells them an address, a user or a password, and every change waits for your approval here.",
                            ),
                            cx,
                        )),
                )
                .when(waiting, |this| {
                    this.child(
                        v_flex()
                            .gap_3()
                            .child(section_title(cx.say("답을 기다리는 요청", "Waiting for you")))
                            .children(self.asks.iter().cloned())
                            .children(self.requests.iter().cloned()),
                    )
                })
                .child(section(
                    cx.say("도구 연결", "Connect a tool"),
                    cx.say(
                        "한 번 연결한 뒤 프로젝트 폴더에서 AI를 열고 “개발 DB에서 최근 주문을 보여 줘”처럼 부탁하세요. 처음 한 번은 그 폴더에 무엇을 열어 줄지 여기서 묻습니다.",
                        "Connect once, open the AI in your project folder and ask something like “show me recent orders from the development database”. The first time, you are asked here what that folder may use.",
                    ),
                    self.connect(cx),
                    cx,
                ))
                .children(self.folders(cx).map(|folders| {
                    section(
                        cx.say("폴더별 허용", "Folders"),
                        cx.say(
                            "폴더마다 프로젝트 하나와 거기서 고른 환경만 보입니다.",
                            "A folder sees one project, and only the environments you chose.",
                        ),
                        folders,
                        cx,
                    )
                }))
                .children(self.databases(cx).map(|databases| {
                    section(
                        cx.say("DB별 권한", "Databases"),
                        cx.say(
                            "폴더에 열어 준 환경이라도 DB마다 여기서 정한 만큼만 할 수 있습니다.",
                            "Whatever a folder may use, each database allows no more than this.",
                        ),
                        databases,
                        cx,
                    )
                })),
        )
    }
}
