//! The only window when DopeDB cannot start, for example because it already runs.

use dopedb_core::error::Error;
use dopedb_core::text::Lang;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

pub struct Problem {
    pub error: Error,
    pub lang: Lang,
}

impl Render for Problem {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(TitleBar::new())
            .child(
                v_flex()
                    .flex_1()
                    .justify_between()
                    .gap_4()
                    .p_6()
                    .child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(
                                Icon::new(IconName::CircleAlert)
                                    .large()
                                    .flex_none()
                                    .text_color(theme.red),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_1()
                                    .child(div().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(
                                        self.lang.pick(
                                            "DopeDB를 시작하지 못했습니다",
                                            "DopeDB could not start",
                                        ),
                                    ))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(theme.muted_foreground)
                                            .child(self.error.message(self.lang).to_owned()),
                                    ),
                            ),
                    )
                    .child(
                        h_flex().justify_end().child(
                            Button::new("quit")
                                .primary()
                                .label(self.lang.pick("종료", "Quit"))
                                .on_click(|_, _, cx| cx.quit()),
                        ),
                    ),
            )
    }
}
