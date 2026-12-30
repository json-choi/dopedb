//! Pieces of forms and dialogs that several screens use.

use std::cell::Cell;
use std::rc::Rc;

use dopedb_core::error::Error;
use gpui_kit::base::{ObservedElement, TestSupportExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, Div, ElementId, Entity, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, px,
};

use crate::look::{Reachable as _, error_box};
use crate::services::Desk as _;

/// A control with its name above it.
pub fn labeled(label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    v_flex()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(label.into()),
        )
        .child(control)
}

/// A button that shows the current choice and opens the others as a menu.
pub fn choice<V: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    options: Vec<(V, SharedString)>,
    current: Option<&V>,
    placeholder: impl Into<SharedString>,
    on_pick: impl Fn(&V, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    choice_in(Button::new(id), options, current, placeholder, on_pick)
}

/// [`choice`] with a button of another size.
pub fn choice_in<V: Clone + PartialEq + 'static>(
    button: Button,
    options: Vec<(V, SharedString)>,
    current: Option<&V>,
    placeholder: impl Into<SharedString>,
    on_pick: impl Fn(&V, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let shown = options
        .iter()
        .find(|(value, _)| Some(value) == current)
        .map_or_else(|| placeholder.into(), |(_, name)| name.clone());
    let current = current.cloned();
    let on_pick = Rc::new(on_pick);
    button
        .outline()
        .justify_between()
        .label(shown)
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            menu = menu.max_h(px(320.)).scrollable(options.len() > 9);
            for (value, name) in &options {
                let on_pick = Rc::clone(&on_pick);
                let picked = value.clone();
                menu = menu.item(
                    PopupMenuItem::new(name.clone())
                        .checked(Some(value) == current.as_ref())
                        .on_click(move |_, window, cx| on_pick(&picked, window, cx)),
                );
            }
            menu
        })
}

type Submit = Rc<dyn Fn(String, &mut App) -> Task<Result<(), Error>>>;

/// Asks for one line of text, such as a name, and stays open while it is not usable.
pub struct Prompt {
    input: Entity<InputState>,
    label: SharedString,
    action: SharedString,
    submit: Submit,
    error: Option<Error>,
    busy: bool,
    _typed: Subscription,
}

impl Prompt {
    pub fn open(
        title: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: &str,
        action: impl Into<SharedString>,
        submit: impl Fn(String, &mut App) -> Task<Result<(), Error>> + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = title.into();
        let (label, action, value) = (label.into(), action.into(), value.to_owned());
        let prompt = cx.new(|cx| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
            Self {
                _typed: cx.subscribe(&input, Self::typed),
                input,
                label,
                action,
                submit: Rc::new(submit),
                error: None,
                busy: false,
            }
        });
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                let input = prompt.read(cx).input.clone();
                input.focus_handle(cx).focus(window, cx);
                input.update(cx, |input, cx| input.select_all(window, cx));
            }
            dialog
                .title(title.clone())
                .w(px(400.))
                .on_ok(on_enter(&prompt, Self::submit))
                .child(prompt.clone())
        });
    }

    fn typed(&mut self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Change) {
            self.error = None;
            cx.notify();
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.input.read(cx).value().trim().is_empty() {
            return;
        }
        self.busy = true;
        cx.notify();
        let value = self.input.read(cx).value().to_string();
        let done = (self.submit)(value, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = done.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => window.close_dialog(cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.input.read(cx).value().trim().is_empty();
        v_flex()
            .gap_4()
            .child(
                labeled(self.label.clone(), Input::new(&self.input))
                    .children(self.error.as_ref().map(|error| error_box(error, cx))),
            )
            .child(
                dialog_buttons(cx).child(
                    Button::new("prompt-ok")
                        .primary()
                        .label(self.action.clone())
                        .disabled(empty)
                        .loading(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
            )
    }
}

/// What Enter does in a dialog around `view`, which closes itself when it is done. A
/// dialog without this or [`no_enter`] closes on Enter and loses what was typed.
pub fn on_enter<V: 'static>(
    view: &Entity<V>,
    act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static {
    let view = view.clone();
    move |_, window, cx| {
        view.update(cx, |view, cx| act(view, window, cx));
        false
    }
}

/// For a dialog in which one of the buttons has to be pressed.
pub fn no_enter(_: &ClickEvent, _: &mut Window, _: &mut App) -> bool {
    false
}

/// The row at the end of a dialog, with its cancel button. Add what goes ahead last.
pub fn dialog_buttons(cx: &App) -> Div {
    h_flex().justify_end().gap_2().child(
        Button::new("cancel")
            .outline()
            .label(cx.say("취소", "Cancel"))
            .on_click(|_, window, cx| window.close_dialog(cx)),
    )
}

/// Asks before something is removed. `text` says what it does and does not touch.
pub fn ask_removal(
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    action: impl Into<SharedString>,
    remove: impl Fn(&mut App) -> Task<Result<(), Error>> + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, text, action) = (title.into(), text.into(), action.into());
    let remove = Rc::new(remove);
    window.open_dialog(cx, move |dialog, _, cx| {
        let remove = Rc::clone(&remove);
        dialog
            .title(title.clone())
            .w(px(420.))
            .on_ok(no_enter)
            .child(
                v_flex()
                    .gap_4()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(text.clone()),
                    )
                    .child(
                        dialog_buttons(cx).child(
                            Button::new("remove")
                                .danger()
                                .label(action.clone())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    report(remove(cx), window, cx);
                                }),
                        ),
                    ),
            )
    });
}

/// Run something nobody is waiting for on screen, and only speak up when it fails.
pub fn report<T: 'static>(task: Task<Result<T, Error>>, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            if let Err(error) = task.await {
                cx.update(|window, cx| show_error(&error, window, cx)).ok();
            }
        })
        .detach();
}

pub fn show_error(error: &Error, window: &mut Window, cx: &mut App) {
    use gpui_kit::component::notification::Notification;
    let message = error.message(cx.lang()).to_owned();
    window.push_notification(Notification::error(message).autohide(false), cx);
}

/// A row of choices that are all visible, for the few that decide the most.
pub fn segment(
    id: impl Into<ElementId>,
    selected: bool,
    label: impl Into<SharedString>,
    cx: &App,
) -> ObservedElement<Stateful<Div>> {
    let theme = cx.theme();
    let label = label.into();
    h_flex()
        .id(id)
        .role(Role::RadioButton)
        .aria_label(label.clone())
        .aria_selected(selected)
        .reachable(cx)
        .test_support()
        .flex_1()
        .min_w_0()
        .h_7()
        .px_1p5()
        .gap_1p5()
        .justify_center()
        .rounded(theme.radius)
        .text_sm()
        .map(|this| {
            if selected {
                this.bg(theme.background)
                    .shadow_xs()
                    .font_weight(FontWeight::MEDIUM)
            } else {
                this.text_color(theme.muted_foreground)
                    .hover(|this| this.text_color(theme.foreground))
            }
        })
        .child(label)
}

/// The groove [`segment`]s sit in.
pub fn segments(cx: &App) -> Div {
    h_flex()
        .p_0p5()
        .gap_0p5()
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
}
