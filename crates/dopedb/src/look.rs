//! How DopeDB looks: its theme, its icons, and the small pieces every screen shares.
//!
//! The app itself has no strong colors. Color means environment, so "production" is
//! recognized before it is read, and danger is the only other thing that may be red.

use std::borrow::Cow;
use std::path::Path;

use dopedb_core::error::Error;
use dopedb_core::model::{Engine, Environment};
use dopedb_core::text::Lang;
use gpui_kit::assets::{Assets, IconName, icon_assets};
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, Theme, ThemeMode, ThemeRegistry};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, AssetSource, BoxShadow, Div, FontWeight, Global, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement as _, Rems, Result, SharedString,
    Styled as _, WeakEntity, canvas, div, px, rems, rgb,
};
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

use crate::services::Desk as _;

icon_assets!(
    AppIcons,
    [
        ArrowDownToLine,
        Braces,
        ChevronsLeftRight,
        CirclePlay,
        CircleStop,
        ClipboardCopy,
        Columns3,
        CornerDownLeft,
        Database,
        Download,
        Eye,
        FileCode,
        FileDown,
        FolderCheck,
        Funnel,
        FunnelPlus,
        FunnelX,
        RotateCcwClock,
        KeyRound,
        Layers,
        LayoutGrid,
        Link2,
        ListFilter,
        Lock,
        LockOpen,
        PanelRight,
        Pencil,
        Plug,
        ShieldAlert,
        Table2,
        TextAlignStart,
        Trash,
        Unplug
    ]
);

/// The icons of the kit's own controls together with the ones DopeDB adds.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match AppIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(AppIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Use DopeDB's own theme for both modes. `mode` is `None` to follow the system.
pub fn dress(mode: Option<ThemeMode>, cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    registry
        .load_themes_from_str(include_str!("../assets/theme.json"))
        .expect("the bundled theme can be read");
    let theme = |name: &str| registry.themes()[name].clone();
    let (light, dark) = (theme("DopeDB Light"), theme("DopeDB Dark"));
    let current = Theme::global_mut(cx);
    current.light_theme = light;
    current.dark_theme = dark;
    // At the top a toast would cover the controls of whatever page is open.
    current.notification.placement = Anchor::BottomRight;
    current.notification.margins.bottom = px(40.);
    set_mode(mode, cx);
}

/// The mode the person chose, or `None` to follow the system.
struct Mode(Option<ThemeMode>);

impl Global for Mode {}

pub fn mode(cx: &App) -> Option<ThemeMode> {
    cx.global::<Mode>().0
}

pub fn set_mode(mode: Option<ThemeMode>, cx: &mut App) {
    cx.set_global(Mode(mode));
    match mode {
        Some(mode) => Theme::change(mode, None, cx),
        None => Theme::sync_system_appearance(None, cx),
    }
}

/// The colors of one environment.
#[derive(Clone, Copy)]
pub struct Tint {
    /// A strong fill, for white text.
    pub solid: Hsla,
    /// Readable on `soft` and on the page.
    pub text: Hsla,
    /// A quiet fill.
    pub soft: Hsla,
}

pub fn tint(environment: Environment, cx: &App) -> Tint {
    let (solid, text, soft) = match (environment, cx.theme().is_dark()) {
        (Environment::Development, false) => (0x0f8b7d, 0x0b665c, 0xdcf1ee),
        (Environment::Development, true) => (0x22877b, 0x7fd6ca, 0x17342f),
        (Environment::Test, false) => (0x3b6fd8, 0x264f9f, 0xe3ebfb),
        (Environment::Test, true) => (0x456fc4, 0xa9c5f8, 0x1c2c47),
        (Environment::Staging, false) => (0xa9670c, 0x855009, 0xfbeed6),
        (Environment::Staging, true) => (0xa3701f, 0xeec27a, 0x3a2c14),
        (Environment::Production, false) => (0xc8323a, 0x9d1f27, 0xfbe3e4),
        (Environment::Production, true) => (0xc13c43, 0xf5a3a7, 0x42201f),
    };
    Tint {
        solid: rgb(solid).into(),
        text: rgb(text).into(),
        soft: rgb(soft).into(),
    }
}

/// The name of an environment on its color. Production is the only filled one, so it
/// also stands out without color.
pub fn environment_tag(environment: Environment, cx: &App) -> Div {
    let tint = tint(environment, cx);
    let production = environment == Environment::Production;
    div()
        .flex_none()
        .px_1p5()
        .rounded_sm()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .bg(if production { tint.solid } else { tint.soft })
        .text_color(if production {
            gpui_kit::white()
        } else {
            tint.text
        })
        .child(environment.name(cx.lang()))
}

pub fn environment_dot(environment: Environment, cx: &App) -> Div {
    div()
        .flex_none()
        .size_2()
        .rounded_full()
        .bg(tint(environment, cx).solid)
}

/// Two letters that tell the engines apart at any size.
pub fn engine_mark(engine: Engine, cx: &App) -> Div {
    let letters = match engine {
        Engine::Postgres => "PG",
        Engine::Mysql => "MY",
        Engine::Sqlite => "SL",
        Engine::D1 => "D1",
    };
    div()
        .flex_none()
        .w(rems(1.6))
        .text_center()
        .rounded_sm()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .text_color(cx.theme().muted_foreground)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(rems(0.68))
        .font_weight(FontWeight::SEMIBOLD)
        .child(letters)
}

/// Something that went wrong, in the words of whoever said it.
pub fn error_box(error: &Error, cx: &App) -> Div {
    let theme = cx.theme();
    let code = error.code.as_ref().map(|code| format!("({code})"));
    div()
        .flex()
        .items_start()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .bg(theme.danger.opacity(0.1))
        .text_sm()
        .child(
            Icon::new(IconName::CircleAlert)
                .small()
                .flex_none()
                .mt_0p5()
                .text_color(theme.red),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(error.message(cx.lang()).to_owned())
                .when_some(code, |this, code| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(code),
                    )
                }),
        )
}

/// A page's own name.
pub fn page_title(title: impl Into<SharedString>) -> Div {
    div()
        .text_xl()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}

pub fn section_title(title: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(title.into())
}

/// Text that explains, quieter than what it explains.
pub fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Code a person can read but not edit here.
pub fn code_block(code: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .w_full()
        .p_3()
        .rounded(theme.radius)
        .bg(theme.muted)
        .font_family(theme.mono_font_family.clone())
        .text_size(theme.mono_font_size)
        .child(code.into())
}

/// What a screen shows while it has nothing: what belongs here and how to start.
pub fn empty(
    icon: IconName,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    cx: &App,
) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .p_6()
        .child(
            Icon::new(icon)
                .size_8()
                .text_color(cx.theme().muted_foreground.opacity(0.6)),
        )
        .child(section_title(title))
        .child(note(text, cx).max_w(rems(28.)).text_center())
}

/// A plain table: names above, lines between, no box of its own. A column without a
/// width takes what is left.
pub fn listing(
    heads: &[(&str, Option<Rems>)],
    rows: impl IntoIterator<Item = Vec<AnyElement>>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let cell = |width: Option<Rems>| {
        div()
            .flex()
            .items_center()
            .min_w_0()
            .min_h(rems(1.75))
            .px_2()
            .map(|this| match width {
                Some(width) => this.w(width).flex_none(),
                None => this.flex_1(),
            })
    };
    let names = heads
        .iter()
        .map(|(name, width)| cell(*width).child((*name).to_owned()));
    let rows = rows.into_iter().map(|row| {
        div()
            .flex()
            .items_start()
            .py_0p5()
            .border_t_1()
            .border_color(theme.border)
            .children(
                row.into_iter()
                    .zip(heads)
                    .map(|(content, (_, width))| cell(*width).child(content)),
            )
    });
    div()
        .flex()
        .flex_col()
        .border_b_1()
        .border_color(theme.border)
        .text_sm()
        .child(
            div()
                .flex()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.muted_foreground)
                .children(names),
        )
        .children(rows)
}

/// How many things wait for the person.
pub fn waiting(number: usize, cx: &App) -> Div {
    div()
        .flex_none()
        .min_w(rems(1.1))
        .px_1()
        .text_center()
        .rounded_full()
        .bg(cx.theme().primary)
        .text_color(cx.theme().primary_foreground)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(number.to_string())
}

/// A moment the way a person says it: today by the clock, before that with the date.
pub fn moment(at: Timestamp, cx: &App) -> String {
    let at = at.to_zoned(TimeZone::system());
    let now = Zoned::now();
    let clock = at.strftime("%H:%M");
    if at.date() == now.date() {
        return clock.to_string();
    }
    let year = (at.year() != now.year()).then(|| at.year());
    match (cx.lang(), year) {
        (Lang::Ko, None) => format!("{}월 {}일 {clock}", at.month(), at.day()),
        (Lang::Ko, Some(year)) => format!("{year}년 {}월 {}일 {clock}", at.month(), at.day()),
        (Lang::En, None) => at.strftime("%b %-d, %H:%M").to_string(),
        (Lang::En, Some(_)) => at.strftime("%b %-d, %Y, %H:%M").to_string(),
    }
}

/// A folder the way a terminal shows it, with the person's home as `~`.
pub fn folder(path: &str) -> String {
    let short = std::env::home_dir().and_then(|home| {
        let inside = Path::new(path).strip_prefix(home).ok()?;
        Some(Path::new("~").join(inside).display().to_string())
    });
    short.unwrap_or_else(|| path.to_owned())
}

/// [`folder`] for a narrow place: the end of a path says the most.
pub fn short_folder(path: &str) -> String {
    let shown = folder(path);
    let parts: Vec<_> = Path::new(&shown).iter().collect();
    if parts.len() <= 4 {
        return shown;
    }
    let end: std::path::PathBuf = parts[parts.len() - 3..].iter().collect();
    format!("…/{}", end.display())
}

/// `1234567` as `1,234,567`.
pub fn count(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// `1행`, `1,200행`, and in English `1 row`, `1,200 rows`.
pub fn rows(number: u64, cx: &App) -> String {
    let digits = count(number);
    let word = if number == 1 { "row" } else { "rows" };
    cx.say(format!("{digits}행"), format!("{digits} {word}"))
}

/// The words of a button, or the same words as its tooltip where there is no room.
pub fn words_or_tip(button: Button, words: &'static str, narrow: bool) -> Button {
    if narrow {
        button.tooltip(words)
    } else {
        button.label(words)
    }
}

/// Tells a view whether it has less room than this, for toolbars that keep only the
/// icons of their buttons then. Put it into the toolbar itself.
pub fn watch_room<T: 'static>(
    least: f32,
    view: WeakEntity<T>,
    narrow: fn(&mut T) -> &mut bool,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let now = bounds.size.width < px(least);
            let changed = view.update(cx, |view, _| *narrow(view) != now);
            if changed.unwrap_or_default() {
                // A view cannot ask to be drawn again while it is being drawn.
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |view, cx| {
                        *narrow(view) = now;
                        cx.notify();
                    })
                    .ok();
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A duration the way a person says it: `38 ms`, `1.4 s`, `3 min 5 s`.
pub fn duration(duration: std::time::Duration, cx: &App) -> String {
    let seconds = duration.as_secs();
    match seconds {
        0 => format!("{} ms", duration.as_millis().max(1)),
        1..60 => {
            let seconds = duration.as_secs_f64();
            cx.say(format!("{seconds:.1}초"), format!("{seconds:.1} s"))
        }
        _ => {
            let (minutes, seconds) = (seconds / 60, seconds % 60);
            cx.say(
                format!("{minutes}분 {seconds}초"),
                format!("{minutes} min {seconds} s"),
            )
        }
    }
}

pub fn icon(name: IconName) -> Icon {
    Icon::new(name).small()
}

/// What the mouse can press, the keyboard can: Tab gets to it, Enter and Space press it.
pub trait Reachable: InteractiveElement + Sized {
    fn reachable(self, cx: &App) -> Self {
        // Inside its edge, where no list around it can cut the line off.
        let line = BoxShadow::new(px(0.), px(0.), cx.theme().ring)
            .spread_radius(px(2.))
            .inset();
        self.tab_index(0)
            .focus_visible(|this| this.shadow(vec![line]))
            // A click leaves the focus where the person types.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            // Enter is for this one, not for the dialog around it.
            .on_key_down(|event, window, _| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                    window.prevent_default();
                }
            })
    }
}

impl<E: InteractiveElement> Reachable for E {}
