//! Adding a database, or changing how one is reached.
//!
//! The fewest fields that can work are asked for, and a pasted connection string fills
//! them all. What the choice of environment means for writes and for AI is said right
//! where it is chosen.

use std::cell::Cell;
use std::path::PathBuf;

use dopedb_core::app::Password;
use dopedb_core::connect::d1::{Account, RemoteDatabase};
use dopedb_core::connect::{address, d1, ssh};
use dopedb_core::error::Error;
use dopedb_core::model::{
    AiAccess, Database, DatabaseId, Engine, Environment, ProjectId, Server, Target, Tls,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputContentType, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, rems,
};

use crate::forms::{choice, dialog_buttons, labeled, on_enter, segment, segments};
use crate::look::{error_box, icon, note, tint};
use crate::services::Desk as _;

pub struct DatabaseForm {
    id: DatabaseId,
    /// Changing a database that is already saved.
    existing: bool,
    project: ProjectId,
    environment: Environment,
    engine: Engine,
    paste: Entity<InputState>,
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    database: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    /// A password is stored, and leaving the field empty keeps it.
    has_password: bool,
    file: Entity<InputState>,
    account_id: Entity<InputState>,
    database_id: Entity<InputState>,
    tls: Tls,
    ca_file: Option<PathBuf>,
    ssh_alias: Option<String>,
    ssh_aliases: Vec<String>,
    more: bool,
    writes_locked: bool,
    ai_access: AiAccess,
    cloudflare: Cloudflare,
    /// The account Wrangler answered with, waiting to be shown in its field.
    fill_account: Option<String>,
    checked: Option<Result<String, Error>>,
    busy: Option<Busy>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Checking,
    Saving,
}

/// The accounts and D1 databases the person's own Wrangler can see.
#[derive(Default)]
struct Cloudflare {
    loading: bool,
    accounts: Vec<Account>,
    databases: Vec<RemoteDatabase>,
    error: Option<Error>,
}

impl DatabaseForm {
    /// Ask for a new database in this place.
    pub fn add(project: ProjectId, environment: Environment, window: &mut Window, cx: &mut App) {
        let target = Target::Postgres(Server {
            host: "localhost".into(),
            port: 5432,
            ..Server::default()
        });
        let blank = Database::new(project, environment, "", target);
        let title = cx.say("DB 추가", "Add database");
        Self::open(blank, false, title, window, cx);
    }

    /// Start from a database of another environment: usually only a few letters differ.
    pub fn add_like(
        database: &Database,
        environment: Environment,
        window: &mut Window,
        cx: &mut App,
    ) {
        let like = Database::new(
            database.project_id,
            environment,
            database.name.clone(),
            database.target.clone(),
        );
        let title = cx.say("DB 추가", "Add database");
        Self::open(like, false, title, window, cx);
    }

    pub fn edit(database: &Database, window: &mut Window, cx: &mut App) {
        let title = cx.say("DB 설정", "Database settings");
        Self::open(database.clone(), true, title, window, cx);
    }

    fn open(
        database: Database,
        existing: bool,
        title: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let form = cx.new(|cx| Self::new(database, existing, window, cx));
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                let form = form.read(cx);
                let input = if existing { &form.name } else { &form.paste };
                input.focus_handle(cx).focus(window, cx);
            }
            dialog
                .title(title)
                .w(px(560.))
                .overlay_closable(false)
                .on_ok(on_enter(&form, Self::save))
                .child(form.clone())
        });
    }

    fn new(
        database: Database,
        existing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |value: String, placeholder: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            })
        };
        let server = database.target.server().cloned().unwrap_or_default();
        let (file, account, remote) = match &database.target {
            Target::Sqlite { path } => (path.display().to_string(), String::new(), String::new()),
            Target::D1 {
                account_id,
                database_id,
            } => (String::new(), account_id.clone(), database_id.clone()),
            _ => Default::default(),
        };
        let port = if server.port == 0 {
            String::new()
        } else {
            server.port.to_string()
        };
        let paste = input(String::new(), "postgres://user:password@host:5432/database");
        let name = input(database.name.clone(), "");
        let host = input(server.host, "localhost");
        let port = input(port, "5432");
        let database_name = input(server.database, "");
        let username = input(server.username, "");
        let password = input(String::new(), "");
        let file = input(file, "");
        let account_id = input(account, "");
        let database_id = input(remote, "");
        password.update(cx, |password, cx| password.set_masked(true, window, cx));

        let subscriptions = vec![
            cx.subscribe_in(&paste, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read_paste(window, cx);
                }
            }),
        ];
        let stored = cx.core();
        let id = database.id;
        let has_password = cx.work(async move { stored.has_password(id).await });
        cx.spawn(async move |this, cx| {
            if let Ok(has) = has_password.await {
                this.update(cx, |this, cx| {
                    this.has_password = has;
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();

        let mut form = Self {
            id: database.id,
            existing,
            project: database.project_id,
            environment: database.environment,
            engine: database.engine(),
            paste,
            name,
            host,
            port,
            database: database_name,
            username,
            password,
            has_password: false,
            file,
            account_id,
            database_id,
            more: server.tls != Tls::default()
                || server.ca_file.is_some()
                || server.ssh_alias.is_some(),
            tls: server.tls,
            ca_file: server.ca_file,
            ssh_alias: server.ssh_alias,
            ssh_aliases: ssh::aliases(),
            writes_locked: database.writes_locked,
            ai_access: database.ai_access,
            cloudflare: Cloudflare::default(),
            fill_account: None,
            checked: None,
            busy: None,
            _subscriptions: subscriptions,
        };
        if form.engine == Engine::D1 {
            form.load_cloudflare(cx);
        }
        form
    }

    /// Fill in everything a pasted connection string says.
    fn read_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = address::parse(&self.paste.read(cx).value()) else {
            return;
        };
        let mut set = |input: &Entity<InputState>, value: String| {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        };
        if let Some(server) = address.target.server() {
            set(&self.host, server.host.clone());
            set(&self.port, server.port.to_string());
            set(&self.database, server.database.clone());
            set(&self.username, server.username.clone());
            self.tls = server.tls;
            self.ca_file = server.ca_file.clone();
        }
        if let Target::Sqlite { path } = &address.target {
            set(&self.file, path.display().to_string());
        }
        if let Some(password) = address.password {
            set(&self.password, password);
        }
        // The address holds the password in plain sight, so it does not stay there.
        set(&self.paste, String::new());
        self.engine = address.target.engine();
        self.checked = None;
        if self.name.read(cx).value().is_empty() {
            let name = match &address.target {
                Target::Sqlite { path } => path
                    .file_stem()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                target => target
                    .server()
                    .map(|server| server.database.clone())
                    .unwrap_or_default(),
            };
            self.name
                .update(cx, |input, cx| input.set_value(name, window, cx));
        }
        cx.notify();
    }

    fn set_engine(&mut self, engine: Engine, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.engine.default_port().map(|port| port.to_string());
        let port = self.port.read(cx).value().to_string();
        if let Some(new) = engine.default_port()
            && (port.is_empty() || Some(port) == was)
        {
            self.port
                .update(cx, |input, cx| input.set_value(new.to_string(), window, cx));
        }
        self.engine = engine;
        self.checked = None;
        if engine == Engine::D1 && self.cloudflare.accounts.is_empty() {
            self.load_cloudflare(cx);
        }
        cx.notify();
    }

    fn set_environment(&mut self, environment: Environment, cx: &mut Context<Self>) {
        // A choice made for the old environment does not carry over to the new one.
        self.environment = environment;
        self.writes_locked = environment.is_guarded();
        self.ai_access = AiAccess::default_for(environment);
        cx.notify();
    }

    fn load_cloudflare(&mut self, cx: &mut Context<Self>) {
        self.cloudflare.loading = true;
        self.cloudflare.error = None;
        let account = self.account_id.read(cx).value().to_string();
        let found = cx.work(async move {
            let accounts = d1::accounts().await?;
            let account = if account.is_empty() {
                accounts.first().map(|account| account.id.clone())
            } else {
                Some(account)
            };
            let databases = match &account {
                Some(account) => d1::databases(account).await?,
                None => Vec::new(),
            };
            Ok::<_, Error>((accounts, account, databases))
        });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                this.cloudflare.loading = false;
                match found {
                    Ok((accounts, account, databases)) => {
                        this.cloudflare.accounts = accounts;
                        this.cloudflare.databases = databases;
                        this.fill_account = account;
                    }
                    Err(error) => this.cloudflare.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn target(&self, cx: &App) -> Target {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let server = || Server {
            host: text(&self.host),
            port: text(&self.port).parse().unwrap_or_default(),
            database: text(&self.database),
            username: text(&self.username),
            tls: self.tls,
            ca_file: self.ca_file.clone(),
            ssh_alias: self.ssh_alias.clone(),
        };
        match self.engine {
            Engine::Postgres => Target::Postgres(server()),
            Engine::Mysql => Target::Mysql(server()),
            Engine::Sqlite => Target::Sqlite {
                path: text(&self.file).into(),
            },
            Engine::D1 => Target::D1 {
                account_id: text(&self.account_id),
                database_id: text(&self.database_id),
            },
        }
    }

    fn password(&self, cx: &App) -> Password {
        if !matches!(self.engine, Engine::Postgres | Engine::Mysql) {
            return Password::Forget;
        }
        let typed = self.password.read(cx).value().to_string();
        if !typed.is_empty() {
            Password::Set(typed)
        } else {
            Password::Keep
        }
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        self.busy = Some(Busy::Checking);
        self.checked = None;
        cx.notify();
        let (core, id) = (cx.core(), self.id);
        let (target, password) = (self.target(cx), self.password(cx));
        let answer = cx.work(async move { core.check(id, &target, &password).await });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                this.checked = Some(answer);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Saving);
        self.checked = None;
        cx.notify();
        let database = Database {
            id: self.id,
            project_id: self.project,
            environment: self.environment,
            name: self.name.read(cx).value().trim().to_owned(),
            target: self.target(cx),
            writes_locked: self.writes_locked,
            ai_access: self.ai_access,
        };
        let password = self.password(cx);
        let core = cx.core();
        let saved = cx.work(async move { core.save_database(&database, password).await });
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match saved {
                    Ok(()) => window.close_dialog(cx),
                    Err(error) => this.checked = Some(Err(error)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                if this.name.read(cx).value().is_empty()
                    && let Some(stem) = path.file_stem()
                {
                    let name = stem.to_string_lossy().into_owned();
                    this.name
                        .update(cx, |input, cx| input.set_value(name, window, cx));
                }
                let path = path.display().to_string();
                this.file
                    .update(cx, |input, cx| input.set_value(path, window, cx));
                this.checked = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ---- Drawing -----------------------------------------------------------

    fn place(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let form = cx.entity();
        let projects = cx
            .library()
            .projects
            .iter()
            .map(|project| (project.id, SharedString::from(project.name.clone())))
            .collect();
        let project = choice(
            "form-project",
            projects,
            Some(&self.project),
            "",
            move |project, _, cx| {
                form.update(cx, |this, cx| {
                    this.project = *project;
                    cx.notify();
                });
            },
        );
        let mut environments = segments(cx);
        for environment in Environment::ALL {
            let selected = self.environment == environment;
            environments = environments.child(
                segment(
                    ("form-environment", environment as usize),
                    selected,
                    environment.name(cx.lang()),
                    cx,
                )
                .when(selected, |this| {
                    let tint = tint(environment, cx);
                    this.bg(tint.soft).text_color(tint.text)
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_environment(environment, cx))),
            );
        }
        h_flex()
            .gap_3()
            .items_end()
            .child(labeled(cx.say("프로젝트", "Project"), project).w(rems(11.)))
            .child(labeled(cx.say("환경", "Environment"), environments).flex_1())
    }

    fn engines(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut engines = segments(cx);
        for engine in Engine::ALL {
            engines = engines.child(
                segment(
                    ("form-engine", engine as usize),
                    self.engine == engine,
                    engine.name(),
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_engine(engine, window, cx);
                })),
            );
        }
        engines
    }

    fn server_fields(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let kept = self.has_password.then(|| {
            note(
                cx.say(
                    "비워 두면 저장된 비밀번호를 그대로 씁니다.",
                    "Leave it empty to keep the stored password.",
                ),
                cx,
            )
            .text_xs()
        });
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(labeled(cx.say("호스트", "Host"), Input::new(&self.host)).flex_1())
                    .child(labeled(cx.say("포트", "Port"), Input::new(&self.port)).w(rems(6.))),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        labeled(cx.say("DB 이름", "Database"), Input::new(&self.database)).flex_1(),
                    )
                    .child(labeled(cx.say("사용자", "User"), Input::new(&self.username)).flex_1())
                    .child(
                        labeled(
                            cx.say("비밀번호", "Password"),
                            Input::new(&self.password)
                                .content_type(InputContentType::Password)
                                .mask_toggle(),
                        )
                        .flex_1()
                        .children(kept),
                    ),
            )
            .child(self.more_fields(cx))
    }

    fn more_fields(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.more {
            return h_flex()
                .child(
                    Button::new("form-more")
                        .ghost()
                        .small()
                        // Lines up with the fields above it.
                        .ml(rems(-0.5))
                        .icon(IconName::ChevronRight)
                        .label(cx.say("암호화 · SSH 설정", "Encryption and SSH"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.more = true;
                            cx.notify();
                        })),
                )
                .into_any_element();
        }
        let form = cx.entity();
        let modes = Tls::ALL
            .into_iter()
            .map(|tls| (tls, SharedString::from(tls_name(tls, cx))))
            .collect();
        let tls = choice("form-tls", modes, Some(&self.tls), "", {
            let form = form.clone();
            move |tls, _, cx| {
                form.update(cx, |this, cx| {
                    this.tls = *tls;
                    cx.notify();
                });
            }
        });
        let mut aliases: Vec<(Option<String>, SharedString)> =
            vec![(None, cx.say("사용 안 함", "Not used").into())];
        aliases.extend(
            self.ssh_aliases
                .iter()
                .map(|alias| (Some(alias.clone()), alias.clone().into())),
        );
        // An alias that is no longer in the file is still shown for what it is.
        if let Some(alias) = &self.ssh_alias
            && !self.ssh_aliases.contains(alias)
        {
            aliases.push((Some(alias.clone()), alias.clone().into()));
        }
        let ssh = choice(
            "form-ssh",
            aliases,
            Some(&self.ssh_alias),
            "",
            move |alias, _, cx| {
                form.update(cx, |this, cx| {
                    this.ssh_alias = alias.clone();
                    cx.notify();
                });
            },
        );
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_3()
                    .child(labeled(cx.say("암호화", "Encryption"), tls).flex_1())
                    .child(labeled(cx.say("SSH 터널", "SSH tunnel"), ssh).flex_1()),
            )
            .child(
                note(
                    cx.say(
                        "SSH는 ~/.ssh/config의 Host 별칭을 그대로 씁니다. 키와 암호는 앱에 저장하지 않습니다.",
                        "SSH uses the Host aliases of ~/.ssh/config as they are. DopeDB never stores keys or passphrases.",
                    ),
                    cx,
                )
                .text_xs(),
            )
            .into_any_element()
    }

    fn sqlite_fields(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        labeled(
            cx.say("파일", "File"),
            h_flex()
                .gap_2()
                .child(div().flex_1().child(Input::new(&self.file)))
                .child(
                    Button::new("form-file")
                        .outline()
                        .label(cx.say("고르기…", "Choose…"))
                        .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
                ),
        )
    }

    fn cloudflare_fields(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let form = cx.entity();
        let account_id = self.account_id.read(cx).value().to_string();
        let database_id = self.database_id.read(cx).value().to_string();
        let accounts = self
            .cloudflare
            .accounts
            .iter()
            .map(|account| (account.id.clone(), account.name.clone().into()))
            .collect();
        let databases = self
            .cloudflare
            .databases
            .iter()
            .map(|database| (database.id.clone(), database.name.clone().into()))
            .collect();
        let loading: &str = if self.cloudflare.loading {
            cx.say("불러오는 중…", "Loading…")
        } else {
            cx.say("고르기", "Choose")
        };
        let pick_account = {
            let form = form.clone();
            move |account: &String, window: &mut Window, cx: &mut App| {
                form.update(cx, |this, cx| {
                    let account = account.clone();
                    this.account_id
                        .update(cx, |input, cx| input.set_value(account, window, cx));
                    this.database_id
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    this.cloudflare.databases.clear();
                    this.load_cloudflare(cx);
                    cx.notify();
                });
            }
        };
        let pick_database = move |database: &String, window: &mut Window, cx: &mut App| {
            form.update(cx, |this, cx| {
                let name = this
                    .cloudflare
                    .databases
                    .iter()
                    .find(|remote| &remote.id == database)
                    .map(|remote| remote.name.clone());
                let database = database.clone();
                this.database_id
                    .update(cx, |input, cx| input.set_value(database, window, cx));
                if this.name.read(cx).value().is_empty()
                    && let Some(name) = name
                {
                    this.name
                        .update(cx, |input, cx| input.set_value(name, window, cx));
                }
                cx.notify();
            });
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        labeled(
                            cx.say("Cloudflare 계정", "Cloudflare account"),
                            choice(
                                "form-account",
                                accounts,
                                Some(&account_id),
                                loading,
                                pick_account,
                            ),
                        )
                        .flex_1(),
                    )
                    .child(
                        labeled(
                            cx.say("D1 DB", "D1 database"),
                            choice(
                                "form-d1",
                                databases,
                                Some(&database_id),
                                loading,
                                pick_database,
                            ),
                        )
                        .flex_1(),
                    ),
            )
            .children(
                self.cloudflare
                    .error
                    .as_ref()
                    .map(|error| error_box(error, cx)),
            )
            .child(note(
                cx.say(
                    "이 컴퓨터에 로그인된 Wrangler를 그대로 씁니다. 앱은 Cloudflare 토큰을 읽지 않습니다.",
                    "Uses the Wrangler signed in on this computer. DopeDB never reads a Cloudflare token.",
                ),
                cx,
            ).text_xs())
    }

    fn rules(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let form = cx.entity();
        let access = AiAccess::ALL
            .into_iter()
            .map(|access| (access, access.name(cx.lang()).into()))
            .collect();
        h_flex()
            .gap_3()
            .items_start()
            .child(
                labeled(
                    cx.say("쓰기", "Writes"),
                    Switch::new("form-lock")
                        .h_8()
                        .checked(!self.writes_locked)
                        .label(if self.writes_locked {
                            cx.say("잠김", "Locked")
                        } else {
                            cx.say("허용", "Allowed")
                        })
                        .on_change(cx.listener(|this, allowed: &bool, _, cx| {
                            this.writes_locked = !allowed;
                            cx.notify();
                        })),
                )
                .w(rems(11.)),
            )
            .child(
                labeled(
                    cx.say("내 AI가 할 수 있는 일", "What my AI may do"),
                    choice(
                        "form-ai",
                        access,
                        Some(&self.ai_access),
                        "",
                        move |access, _, cx| {
                            form.update(cx, |this, cx| {
                                this.ai_access = *access;
                                cx.notify();
                            });
                        },
                    ),
                )
                .flex_1(),
            )
    }

    fn answer(&self, cx: &App) -> Option<AnyElement> {
        match self.checked.as_ref()? {
            Ok(version) => Some(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().success.opacity(0.12))
                    .text_sm()
                    .child(icon(IconName::CircleCheck).text_color(cx.theme().green))
                    .child(cx.say(
                        format!("연결했습니다: {version}"),
                        format!("Connected: {version}"),
                    ))
                    .into_any_element(),
            ),
            Err(error) => Some(error_box(error, cx).into_any_element()),
        }
    }
}

pub fn tls_name(tls: Tls, cx: &App) -> &'static str {
    match tls {
        Tls::Off => cx.say("안 함", "Off"),
        Tls::Prefer => cx.say("가능하면 암호화", "When the server offers it"),
        Tls::Require => cx.say("항상 암호화", "Always"),
        Tls::Verify => cx.say(
            "항상 암호화 + 인증서 확인",
            "Always, and check the certificate",
        ),
    }
}

impl Render for DatabaseForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(account) = self.fill_account.take() {
            self.account_id
                .update(cx, |input, cx| input.set_value(account, window, cx));
        }
        let fields = match self.engine {
            Engine::Postgres | Engine::Mysql => self.server_fields(cx).into_any_element(),
            Engine::Sqlite => self.sqlite_fields(cx).into_any_element(),
            Engine::D1 => self.cloudflare_fields(cx).into_any_element(),
        };
        let busy = self.busy.is_some();
        v_flex()
            .gap_4()
            .when(!self.existing, |this| {
                this.child(labeled(
                    cx.say(
                        "연결 문자열이 있으면 붙여넣으세요",
                        "Paste a connection string, if you have one",
                    ),
                    Input::new(&self.paste),
                ))
            })
            .child(self.place(cx))
            .child(labeled(cx.say("이름", "Name"), Input::new(&self.name)))
            .child(self.engines(cx))
            .child(fields)
            .child(self.rules(cx))
            .children(self.answer(cx))
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        Button::new("form-check")
                            .outline()
                            .label(cx.say("연결 확인", "Test connection"))
                            .loading(self.busy == Some(Busy::Checking))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.check(cx))),
                    )
                    .child(
                        dialog_buttons(cx).child(
                            Button::new("form-save")
                                .primary()
                                .label(cx.say("저장", "Save"))
                                .loading(self.busy == Some(Busy::Saving))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                        ),
                    ),
            )
    }
}
