//! What every screen needs: the core, the runtime its work runs on, the language of
//! the app, the projects, and the news the core sends.

use std::future::Future;

use dopedb_core::ai::Ai;
use dopedb_core::app::{App as Core, Event};
use dopedb_core::error::Error;
use dopedb_core::model::{Database, DatabaseId, Environment, Project, ProjectId};
use dopedb_core::paths::Paths;
use dopedb_core::store::SqlTab;
use dopedb_core::text::Lang;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Global, Subscription, Task, Window,
};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::broadcast::error::RecvError;

use crate::work::Place;

/// What was opened before there was a window.
pub struct Opened {
    pub runtime: Runtime,
    pub core: Core,
    pub ai: Ai,
    pub paths: Paths,
    pub library: Library,
    pub lang: Lang,
}

/// What a person had open the last time.
#[derive(Default)]
pub struct Saved {
    pub tabs: Vec<SqlTab>,
    pub place: Option<Place>,
}

impl Saved {
    pub async fn read(core: &Core) -> Result<Self, Error> {
        let place = core.store().setting("place").await?;
        Ok(Self {
            tabs: core.store().sql_tabs().await?,
            place: place.as_deref().and_then(Place::parse),
        })
    }
}

struct Services {
    runtime: Handle,
    core: Core,
    ai: Ai,
    paths: Paths,
    lang: Lang,
    news: Entity<News>,
    library: Entity<Library>,
}

impl Global for Services {}

/// Passes on what the core announces. Subscribe to it instead of asking again.
pub struct News;

impl EventEmitter<Event> for News {}

/// The projects and their databases, always as the core has them now.
#[derive(Default)]
pub struct Library {
    pub projects: Vec<Project>,
    pub databases: Vec<Database>,
}

impl Library {
    pub async fn read(core: &Core) -> Result<Self, Error> {
        Ok(Self {
            projects: core.store().projects().await?,
            databases: core.store().databases().await?,
        })
    }

    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    pub fn database(&self, id: DatabaseId) -> Option<&Database> {
        self.databases.iter().find(|database| database.id == id)
    }

    /// The databases of one project in one environment.
    pub fn at(
        &self,
        project: ProjectId,
        environment: Environment,
    ) -> impl Iterator<Item = &Database> {
        self.databases.iter().filter(move |database| {
            database.project_id == project && database.environment == environment
        })
    }
}

/// What the app object can answer on every screen.
pub trait Desk {
    fn core(&self) -> Core;
    fn ai(&self) -> Ai;
    fn paths(&self) -> Paths;
    fn news(&self) -> Entity<News>;
    fn library_entity(&self) -> Entity<Library>;
    fn library(&self) -> &Library;
    fn lang(&self) -> Lang;

    /// The words in the language of the app.
    fn say<T>(&self, ko: T, en: T) -> T {
        self.lang().pick(ko, en)
    }

    /// Run something of the core's outside the screen's own thread.
    fn work<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> Task<T>;
}

impl Desk for App {
    fn core(&self) -> Core {
        self.global::<Services>().core.clone()
    }

    fn ai(&self) -> Ai {
        self.global::<Services>().ai.clone()
    }

    fn paths(&self) -> Paths {
        self.global::<Services>().paths.clone()
    }

    fn news(&self) -> Entity<News> {
        self.global::<Services>().news.clone()
    }

    fn library_entity(&self) -> Entity<Library> {
        self.global::<Services>().library.clone()
    }

    fn library(&self) -> &Library {
        self.global::<Services>().library.read(self)
    }

    fn lang(&self) -> Lang {
        self.global::<Services>().lang
    }

    fn work<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> Task<T> {
        let running = self.global::<Services>().runtime.spawn(work);
        self.background_spawn(async move {
            match running.await {
                Ok(value) => value,
                // Nothing here is ever aborted, so this carries on a panic.
                Err(error) => std::panic::resume_unwind(error.into_panic()),
            }
        })
    }
}

/// Make the core available to the screens, and keep them up to date.
pub fn start(opened: Opened, cx: &mut App) {
    let news = cx.new(|_| News);
    let library = cx.new(|_| opened.library);
    let mut events = opened.core.events();
    cx.set_global(Services {
        runtime: opened.runtime.handle().clone(),
        core: opened.core,
        ai: opened.ai,
        paths: opened.paths,
        lang: opened.lang,
        news: news.clone(),
        library: library.clone(),
    });
    // Dropping the runtime would stop the connections; it ends with the app.
    std::mem::forget(opened.runtime);

    cx.spawn(async move |cx| {
        loop {
            let event = match events.recv().await {
                Ok(event) => event,
                // Too much happened at once. Whatever was missed, the library is what
                // every screen builds on.
                Err(RecvError::Lagged(_)) => Event::Library,
                Err(RecvError::Closed) => return,
            };
            if event == Event::Library {
                let core = cx.update(|cx| cx.core());
                let read = cx.update(|cx| cx.work(async move { Library::read(&core).await }));
                if let Ok(new) = read.await {
                    library.update(cx, |library, cx| {
                        *library = new;
                        cx.notify();
                    });
                }
            }
            news.update(cx, |_, cx| cx.emit(event));
        }
    })
    .detach();

    cx.on_app_quit(|cx| {
        let core = cx.core();
        cx.work(async move { core.close_all().await })
    })
    .detach();
}

/// Runs when the language changes, for words that are set once and not at every drawing.
pub fn on_new_lang<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    change: impl FnMut(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> Subscription {
    cx.observe_global_in::<Services>(window, change)
}

/// Change the language everywhere at once.
pub fn set_lang(lang: Lang, cx: &mut App) {
    cx.global_mut::<Services>().lang = lang;
    gpui_kit::component::set_locale(lang.as_str());
    cx.refresh_windows();
}
