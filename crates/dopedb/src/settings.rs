//! The few things a person can set for the app itself.

use dopedb_core::text::Lang;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, ThemeMode, h_flex, v_flex};
use gpui_kit::{
    App, Context, Div, IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};

use crate::bring;
use crate::forms::{report, segment, segments};
use crate::look::{self, folder, note, page_title};
use crate::services::{self, Desk as _};
use crate::shell;

const RELEASES: &str = "https://github.com/json-choi/dopedb/releases";

pub struct SettingsPage;

fn save(key: &'static str, value: &'static str, window: &mut Window, cx: &mut App) {
    let core = cx.core();
    let saving = cx.work(async move { core.store().set_setting(key, value).await });
    report(saving, window, cx);
}

/// One setting: what it is on the left, the control on the right.
fn row(name: &'static str, about: Option<String>, control: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .justify_between()
        .gap_6()
        .py_3()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .text_sm()
                .child(name)
                .children(about.map(|about| note(about, cx))),
        )
        .child(div().flex_none().child(control))
}

impl SettingsPage {
    fn language(cx: &App) -> impl IntoElement + use<> {
        let mut languages = segments(cx).w(rems(16.));
        for (lang, name) in [(Lang::Ko, "한국어"), (Lang::En, "English")] {
            languages = languages.child(
                segment(("language", lang as usize), cx.lang() == lang, name, cx).on_click(
                    move |_, window, cx| {
                        services::set_lang(lang, cx);
                        shell::set_menus(cx);
                        save("language", lang.as_str(), window, cx);
                    },
                ),
            );
        }
        languages
    }

    fn theme(cx: &App) -> impl IntoElement + use<> {
        let mut modes = segments(cx).w(rems(16.));
        for (index, (mode, name, key)) in [
            (None, cx.say("시스템", "System"), "system"),
            (Some(ThemeMode::Light), cx.say("밝게", "Light"), "light"),
            (Some(ThemeMode::Dark), cx.say("어둡게", "Dark"), "dark"),
        ]
        .into_iter()
        .enumerate()
        {
            modes = modes.child(
                segment(("theme", index), look::mode(cx) == mode, name, cx).on_click(
                    move |_, window, cx| {
                        look::set_mode(mode, cx);
                        save("theme", key, window, cx);
                    },
                ),
            );
        }
        modes
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = cx.paths().root().to_owned();
        let shown = folder(&data.display().to_string());
        v_flex().size_full().overflow_y_scrollbar().child(
            v_flex()
                .p_6()
                .gap_4()
                .max_w(rems(48.))
                .child(page_title(cx.say("설정", "Settings")))
                .child(
                    v_flex()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(row(cx.say("언어", "Language"), None, Self::language(cx), cx))
                        .child(row(cx.say("화면 모드", "Appearance"), None, Self::theme(cx), cx))
                        .child(row(
                            cx.say("이전 버전의 연결", "Earlier connections"),
                            Some(
                                cx.say(
                                    "DopeDB 0.8 이하에서 저장한 연결을 골라 가져옵니다.",
                                    "Choose which connections of DopeDB 0.8 and earlier to bring over.",
                                )
                                .to_owned(),
                            ),
                            Button::new("bring-over")
                                .outline()
                                .small()
                                .label(cx.say("가져오기…", "Bring over…"))
                                .on_click(|_, window, cx| bring::open(window, cx)),
                            cx,
                        ))
                        .child(row(
                            cx.say("데이터 폴더", "Data folder"),
                            Some(cx.say(
                                format!("{shown}. 비밀번호는 여기가 아니라 시스템 키체인에 있습니다."),
                                format!("{shown}. Passwords are in the system keychain instead."),
                            )),
                            Button::new("show-data")
                                .outline()
                                .small()
                                .label(cx.say("폴더 열기", "Show folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&data)),
                            cx,
                        ))
                        .child(row(
                            cx.say("버전", "Version"),
                            Some(concat!("DopeDB ", env!("CARGO_PKG_VERSION")).to_owned()),
                            Button::new("releases")
                                .outline()
                                .small()
                                .label(cx.say("새 버전 확인", "Check for a new version"))
                                .on_click(|_, _, cx| cx.open_url(RELEASES)),
                            cx,
                        )),
                ),
        )
    }
}
