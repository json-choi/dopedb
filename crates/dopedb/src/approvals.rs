//! What an AI tool asks for and only a person answers: the project a folder may use,
//! and SQL that changes something. Nothing here has the keyboard when it appears, so a
//! key pressed for something else never says yes.

use std::path::Path;

use dopedb_core::ai::{Ask, Place, Reach, RequestState, WriteRequest};
use dopedb_core::app::Agreed;
use dopedb_core::error::Error;
use dopedb_core::model::{Environment, ProjectId};
use dopedb_core::safety::policy::Confirm;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px, rems,
};

use crate::confirm::changes;
use crate::forms::{choice, dialog_buttons, labeled, no_enter, report, show_error};
use crate::look::{environment_tag, error_box, folder, moment, note, rows};
use crate::services::Desk as _;
use crate::shell::{Go, Page, go};

/// One project and the environments of it that a folder may use.
pub struct AllowForm {
    project: Option<ProjectId>,
    environments: Vec<Environment>,
}

impl AllowForm {
    /// Starts with what holds now, or with a guess: the project named like the folder,
    /// and everything but production.
    pub fn new(place: &Place, now: Option<&Reach>, cx: &App) -> Self {
        if let Some(reach) = now {
            return Self {
                project: Some(reach.project_id),
                environments: reach.environments.clone(),
            };
        }
        let plain = |name: &str| -> String {
            let letters = name.chars().filter(|c| c.is_alphanumeric());
            letters.flat_map(char::to_lowercase).collect()
        };
        let folder = Path::new(&place.folder).file_name().unwrap_or_default();
        let folder = plain(&folder.to_string_lossy());
        let projects = &cx.library().projects;
        let project = projects
            .iter()
            .find(|project| plain(&project.name) == folder)
            .or(match projects.as_slice() {
                [only] => Some(only),
                _ => None,
            });
        Self {
            project: project.map(|project| project.id),
            environments: vec![
                Environment::Development,
                Environment::Test,
                Environment::Staging,
            ],
        }
    }

    pub fn reach(&self) -> Option<Reach> {
        if self.environments.is_empty() {
            return None;
        }
        Some(Reach {
            project_id: self.project?,
            environments: self.environments.clone(),
        })
    }

    fn set(&mut self, environment: Environment, on: bool) {
        self.environments.retain(|known| *known != environment);
        if on {
            self.environments.push(environment);
            self.environments.sort();
        }
    }

    /// Change what a folder may use, outside of a request.
    pub fn open(place: Place, now: &Reach, always: bool, window: &mut Window, cx: &mut App) {
        let form = cx.new(|cx| Self::new(&place, Some(now), cx));
        let title = cx.say("열어 준 범위 바꾸기", "Change what it may use");
        window.open_dialog(cx, move |dialog, _, cx| {
            let place = place.clone();
            let reach = form.read(cx).reach();
            dialog.title(title).w(px(460.)).on_ok(no_enter).child(
                v_flex()
                    .gap_4()
                    .child(note(
                        format!("{} · {}", place.client_name(), folder(&place.folder)),
                        cx,
                    ))
                    .child(form.clone())
                    .child(
                        dialog_buttons(cx).child(
                            Button::new("save-reach")
                                .primary()
                                .label(cx.say("저장", "Save"))
                                .disabled(reach.is_none())
                                .on_click(move |_, window, cx| {
                                    let Some(reach) = reach.clone() else { return };
                                    let (ai, place) = (cx.ai(), place.clone());
                                    window.close_dialog(cx);
                                    let saving = cx
                                        .work(async move { ai.allow(&place, reach, always).await });
                                    report(saving, window, cx);
                                }),
                        ),
                    ),
            )
        });
    }
}

impl Render for AllowForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let projects: Vec<(ProjectId, SharedString)> = cx
            .library()
            .projects
            .iter()
            .map(|project| (project.id, project.name.clone().into()))
            .collect();
        let form = cx.entity();
        let project = choice(
            "allow-project",
            projects,
            self.project.as_ref(),
            cx.say("프로젝트 고르기", "Choose a project"),
            move |project, _, cx| {
                form.update(cx, |this, cx| {
                    this.project = Some(*project);
                    cx.notify();
                });
            },
        );
        let mut environments = h_flex().h_8().gap_4();
        for environment in Environment::ALL {
            environments = environments.child(
                Checkbox::new(("allow-environment", environment as usize))
                    .label(environment.name(cx.lang()))
                    .checked(self.environments.contains(&environment))
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        this.set(environment, *on);
                        cx.notify();
                    })),
            );
        }
        h_flex()
            .flex_wrap()
            .items_start()
            .gap_x_6()
            .gap_y_3()
            .child(labeled(cx.say("프로젝트", "Project"), project).w(rems(13.)))
            .child(labeled(
                cx.say("열어 줄 환경", "Environments"),
                environments,
            ))
    }
}

/// The frame of something that waits for an answer, with its head.
fn card(
    place: &Place,
    what: &str,
    since: jiff::Timestamp,
    cx: &App,
) -> impl IntoElement + ParentElement + use<> {
    v_flex()
        .id("card")
        .role(Role::Group)
        .aria_label(format!("{} · {what}", place.client_name()))
        .test_support()
        .gap_3()
        .p_4()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
        .child(head(place, what, since, cx))
}

/// Which tool asks for what, and since when.
fn head(place: &Place, what: &str, since: jiff::Timestamp, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .justify_between()
        .gap_4()
        .child(
            h_flex()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{} · {what}", place.client_name())),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(folder(&place.folder)),
                ),
        )
        .child(
            div()
                .flex_none()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(moment(since, cx)),
        )
}

/// An AI tool works in a folder nobody decided about yet.
pub struct AskCard {
    ask: Ask,
    form: Entity<AllowForm>,
    busy: bool,
    error: Option<Error>,
    _form: Subscription,
}

impl AskCard {
    pub fn new(ask: Ask, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| AllowForm::new(&ask.place, None, cx));
        Self {
            _form: cx.observe(&form, |_, _, cx| cx.notify()),
            ask,
            form,
            busy: false,
            error: None,
        }
    }

    pub fn id(&self) -> u64 {
        self.ask.id
    }

    pub fn place(&self) -> &Place {
        &self.ask.place
    }

    fn answer(&mut self, always: Option<bool>, cx: &mut Context<Self>) {
        let (ai, place) = (cx.ai(), self.ask.place.clone());
        let reach = self.form.read(cx).reach();
        let answering = cx.work(async move {
            match (always, reach) {
                (Some(always), Some(reach)) => ai.allow(&place, reach, always).await,
                (Some(_), None) => Ok(()),
                (None, _) => ai.decline_place(&place).await,
            }
        });
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = answering.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                this.error = result.err();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for AskCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let place = &self.ask.place;
        let what = cx.say("DB 접근 요청", "database access request");
        let card = card(place, what, self.ask.since, cx);
        if cx.library().projects.is_empty() {
            return card.child(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(note(
                        cx.say(
                            "아직 프로젝트가 없습니다. 프로젝트와 DB를 먼저 추가하면 여기서 열어 줄 수 있습니다.",
                            "There is no project yet. Add a project and its databases first, then let the tool use them here.",
                        ),
                        cx,
                    ))
                    .child(
                        Button::new("ask-projects")
                            .outline()
                            .small()
                            .label(cx.say("프로젝트로 가기", "Go to projects"))
                            .on_click(|_, window, cx| go(Go::Page(Page::Projects), window, cx)),
                    ),
            );
        }
        let folderless = place.folder.is_empty();
        let ready = self.form.read(cx).reach().is_some() && !self.busy;
        card.child(note(
                if folderless {
                    cx.say(
                        "폴더 없이 연결한 도구라서 다음에 알아볼 수 없습니다. 앱을 끌 때까지만 허용할 수 있습니다.",
                        "This tool works in no folder, so it cannot be recognized next time. You can allow it until DopeDB closes.",
                    )
                } else {
                    cx.say(
                        "이 폴더에서 일하는 AI에게 열어 줄 프로젝트와 환경을 고르세요. 고르지 않은 DB는 있는지조차 알 수 없습니다.",
                        "Choose the project and the environments the AI may use from this folder. It cannot even see that other databases exist.",
                    )
                },
                cx,
            ))
            .child(self.form.clone())
            .children(self.error.as_ref().map(|error| error_box(error, cx)))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("ask-decline")
                            .outline()
                            .label(cx.say("거절", "Decline"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.answer(None, cx))),
                    )
                    .child(
                        Button::new("ask-now")
                            .map(|this| if folderless { this.primary() } else { this.outline() })
                            .label(cx.say("앱을 끌 때까지 허용", "Allow until DopeDB closes"))
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, _, cx| this.answer(Some(false), cx))),
                    )
                    .when(!folderless, |this| {
                        this.child(
                            Button::new("ask-always")
                                .primary()
                                .label(cx.say("이 폴더는 항상 허용", "Always allow this folder"))
                                .disabled(!ready)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.answer(Some(true), cx)),
                                ),
                        )
                    }),
            )
    }
}

/// SQL that changes something, waiting for a person.
pub struct RequestCard {
    request: WriteRequest,
    name: Entity<InputState>,
    /// What the AI is told when the answer is no.
    reply: Entity<InputState>,
    error: Option<Error>,
    _typed: Subscription,
}

impl RequestCard {
    pub fn new(request: WriteRequest, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name =
            cx.new(|cx| InputState::new(window, cx).placeholder(request.database.name.clone()));
        let hint = cx.say(
            "거절한다면 AI에게 전할 말 (선택)",
            "If you decline, a word for the AI (optional)",
        );
        let reply = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        Self {
            _typed: cx.subscribe(&name, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            request,
            name,
            reply,
            error: None,
        }
    }

    pub fn request(&self) -> &WriteRequest {
        &self.request
    }

    pub fn set(&mut self, request: WriteRequest, cx: &mut Context<Self>) {
        self.request = request;
        cx.notify();
    }

    fn agreed(&self, cx: &App) -> Option<Agreed> {
        match self.request.confirm {
            Confirm::None | Confirm::Button => Some(Agreed::Button),
            Confirm::TypeName => {
                let typed = self.name.read(cx).value().trim().to_owned();
                (typed == self.request.database.name).then_some(Agreed::Typed(typed))
            }
        }
    }

    fn approve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(agreed) = self.agreed(cx) else {
            return;
        };
        self.error = None;
        let (ai, id) = (cx.ai(), self.request.id.clone());
        let running = cx.work(async move { ai.approve(&id, &agreed).await });
        let request = self.request.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            // The card is gone once the request is answered, so the result is a toast.
            cx.update(|window, cx| {
                let place = format!(
                    "{} · {} · {}",
                    request.project,
                    request.database.environment.name(cx.lang()),
                    request.database.name
                );
                match result {
                    Ok(outcome) => match outcome.error {
                        Some(error) => show_error(&error, window, cx),
                        None => {
                            let changed = outcome.results.iter().filter_map(|r| r.affected);
                            let changed = changed.reduce(|all, more| all + more);
                            let text = match changed.map(|number| rows(number, cx)) {
                                Some(rows) => cx.say(
                                    format!("{rows}을 바꿨습니다. 결과는 AI에게도 전달했습니다."),
                                    format!("{rows} changed. The AI was told too."),
                                ),
                                None => cx
                                    .say(
                                        "실행했습니다. 결과는 AI에게도 전달했습니다.",
                                        "Done. The AI was told too.",
                                    )
                                    .to_owned(),
                            };
                            window.push_notification(Notification::success(text).title(place), cx);
                        }
                    },
                    Err(error) => {
                        let shown = this.update(cx, |this, cx| {
                            this.error = Some(error.clone());
                            cx.notify();
                        });
                        if shown.is_err() {
                            show_error(&error, window, cx);
                        }
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn decline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (ai, id) = (cx.ai(), self.request.id.clone());
        let reply = self.reply.read(cx).value().to_string();
        let declining = cx.work(async move { ai.decline(&id, &reply).await });
        report(declining, window, cx);
    }

    fn answers(&self, cx: &mut Context<Self>) -> Div {
        let row = h_flex().gap_2();
        if self.request.state == RequestState::Running {
            return row
                .justify_end()
                .child(Spinner::new().small())
                .child(note(cx.say("실행 중…", "Running…"), cx))
                .child(
                    Button::new("request-stop")
                        .outline()
                        .label(cx.say("중지", "Stop"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.ai().stop(&this.request.id);
                        })),
                );
        }
        let production = self.request.database.environment == Environment::Production;
        let ready = self.agreed(cx).is_some();
        row.child(div().flex_1().child(Input::new(&self.reply)))
            .child(
                Button::new("request-decline")
                    .outline()
                    .label(cx.say("거절", "Decline"))
                    .on_click(cx.listener(|this, _, window, cx| this.decline(window, cx))),
            )
            .child(
                Button::new("request-approve")
                    .map(|this| {
                        if production {
                            this.danger()
                        } else {
                            this.primary()
                        }
                    })
                    .label(cx.say("승인하고 실행", "Approve and run"))
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.approve(window, cx))),
            )
    }
}

impl Render for RequestCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let answers = self.answers(cx);
        let request = &self.request;
        let database = &request.database;
        let muted = cx.theme().muted_foreground;
        let what = cx.say(
            format!("쓰기 요청 {}", request.id),
            format!("write request {}", request.id),
        );
        card(&request.place, &what, request.since, cx)
            .child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(environment_tag(database.environment, cx))
                    .child(div().text_color(muted).child(request.project.clone()))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(database.name.clone()),
                    ),
            )
            .children(request.reason.as_ref().map(|reason| {
                h_flex()
                    .items_start()
                    .gap_2()
                    .text_sm()
                    .child(
                        div()
                            .flex_none()
                            .text_color(muted)
                            .child(cx.say("AI가 적은 이유", "The AI says")),
                    )
                    .child(div().min_w_0().child(reason.clone()))
            }))
            .child(changes(&request.statements, Some(&request.matches), cx))
            .children(self.error.as_ref().map(|error| error_box(error, cx)))
            .when(
                request.confirm == Confirm::TypeName && request.state == RequestState::Waiting,
                |this| {
                    let name = &database.name;
                    this.child(
                        labeled(
                            cx.say(
                                format!("승인하려면 DB 이름 ‘{name}’을 입력하세요"),
                                format!("Type the database name “{name}” to approve"),
                            ),
                            Input::new(&self.name),
                        )
                        .max_w(rems(26.)),
                    )
                },
            )
            .child(answers)
    }
}
