//! A grid of rows, whether they come from a query or from a table, and the selected
//! row spelled out next to it.

use std::collections::HashSet;

use dopedb_core::browse::{Filter, Sort, Test};
use dopedb_core::catalog::ForeignKey;
use dopedb_core::exec::{Cell, ResultSet};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::table::{
    Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState,
};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FontWeight, Global,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window,
    div, px, rems,
};

use crate::look::{count, icon};
use crate::services::Desk as _;

/// Longer values are cut in the grid; the row next to it has all of them.
const CELL_CHARS: usize = 240;
/// Rows looked at to choose how wide the columns are.
const SAMPLE: usize = 60;
const NARROWEST: f32 = 64.;
const WIDEST: f32 = 340.;

/// What a person asked for in the grid of a table.
pub enum GridEvent {
    Sort(Option<Sort>),
    Filter(Filter),
    /// Show the row this one refers to.
    Follow(ForeignKey, Vec<Cell>),
}

/// What is known about the rows when they come straight from one table.
#[derive(Default)]
pub struct FromTable {
    pub key: HashSet<String>,
    pub links: Vec<ForeignKey>,
    pub sort: Option<Sort>,
    /// How many rows come before the first one here.
    pub skipped: usize,
}

pub struct Grid {
    table: Entity<TableState<Rows>>,
    row: Option<usize>,
    _events: Subscription,
    _details: Subscription,
}

impl EventEmitter<GridEvent> for Grid {}

/// Whether the selected row is spelled out, in every grid at once.
#[derive(Default)]
struct Details(bool);

impl Global for Details {}

impl Grid {
    pub fn new(
        set: ResultSet,
        from_table: Option<FromTable>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let rows = Rows::new(set, from_table, cx.weak_entity());
        let table = cx.new(|cx| {
            TableState::new(rows, window, cx)
                .cell_selectable(true)
                .row_selectable(false)
                .col_selectable(false)
                .row_header(false)
                .col_movable(false)
        });
        cx.default_global::<Details>();
        Self {
            _events: cx.subscribe(&table, Self::on_table),
            _details: cx.observe_global::<Details>(|_, cx| cx.notify()),
            table,
            row: None,
        }
    }

    /// Show other rows, keeping the widths a person chose when the columns are the same.
    pub fn show(&mut self, set: ResultSet, from_table: Option<FromTable>, cx: &mut Context<Self>) {
        let grid = cx.weak_entity();
        self.row = None;
        self.table.update(cx, |table, cx| {
            let mut rows = Rows::new(set, from_table, grid);
            let old = table.delegate();
            if old.set.columns == rows.set.columns {
                rows.widths.clone_from(&old.widths);
            }
            *table.delegate_mut() = rows;
            table.clear_selection(cx);
            table.refresh(cx);
            if !table.delegate().set.rows.is_empty() {
                table.scroll_to_row(0, cx);
            }
        });
        cx.notify();
    }

    fn on_table(
        &mut self,
        table: Entity<TableState<Rows>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TableEvent::SelectCell(row, _) | TableEvent::RightClickedCell(row, _) => {
                self.row = Some(*row);
                cx.notify();
            }
            TableEvent::DoubleClickedCell(row, _) => {
                self.row = Some(*row);
                cx.set_global(Details(true));
            }
            TableEvent::ClearSelection => {
                self.row = None;
                cx.notify();
            }
            TableEvent::ColumnWidthsChanged(widths) => {
                let widths = widths.iter().skip(1).copied().collect();
                table.update(cx, |table, _| table.delegate_mut().widths = widths);
            }
            _ => {}
        }
    }

    /// The button that shows or hides the selected row, for the bar above a grid.
    pub fn details_button(cx: &App) -> impl IntoElement + use<> {
        let open = cx.try_global::<Details>().is_some_and(|details| details.0);
        Button::new("row-details")
            .ghost()
            .small()
            .icon(IconName::PanelRight)
            .tooltip(cx.say("행 상세", "Row details"))
            .selected(open)
            .on_click(move |_, _, cx| cx.set_global(Details(!open)))
    }

    fn details(&self, cx: &App) -> impl IntoElement + use<> {
        let rows = self.table.read(cx).delegate();
        let row = self
            .row
            .and_then(|row| Some((row, rows.set.rows.get(row)?)));
        let title = row.map_or_else(
            || cx.say("행 상세", "Row details").to_owned(),
            |(row, _)| {
                let number = count((rows.table.skipped + row + 1) as u64);
                cx.say(format!("{number}행"), format!("Row {number}"))
            },
        );
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .h_8()
                    .pl_3()
                    .pr_1()
                    .justify_between()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
                    .child(
                        Button::new("close-details")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip(cx.say("닫기", "Close"))
                            .on_click(|_, _, cx| cx.set_global(Details(false))),
                    ),
            )
            .child(match row {
                None => div()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(cx.say(
                        "행을 고르면 모든 열의 값이 여기에 나옵니다.",
                        "Select a row to see every column of it here.",
                    ))
                    .into_any_element(),
                Some((_, cells)) => v_flex()
                    .id("row-fields")
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .gap_3()
                    .children(rows.set.columns.iter().zip(cells).enumerate().map(
                        |(index, (column, cell))| {
                            field(index, &column.name, &column.type_name, cell, cx)
                        },
                    ))
                    .overflow_y_scrollbar()
                    .into_any_element(),
            })
    }
}

impl Render for Grid {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = cx.global::<Details>().0;
        h_resizable("grid")
            .child(
                resizable_panel().child(
                    div()
                        .size_full()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(cx.theme().mono_font_size)
                        .child(DataTable::new(&self.table).bordered(false).xsmall()),
                ),
            )
            .child(
                resizable_panel()
                    .size(px(320.))
                    .size_range(px(220.)..px(720.))
                    .fixed()
                    .visible(open)
                    .child(self.details(cx)),
            )
    }
}

/// One column of the selected row, with its whole value.
fn field(
    index: usize,
    name: &str,
    type_name: &str,
    cell: &Cell,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let text = match cell {
        Cell::Json(json) => Some(pretty_json(json)),
        cell => cell.text().map(|text| text.into_owned()),
    };
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .gap_1p5()
                .text_xs()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .child(type_name.to_owned()),
                )
                .when_some(text.clone(), |this, text| {
                    this.child(
                        Clipboard::new(("copy-field", index))
                            .value(text)
                            .tooltip(cx.say("값 복사", "Copy value")),
                    )
                }),
        )
        .child(
            div()
                .font_family(theme.mono_font_family.clone())
                .text_size(theme.mono_font_size)
                .map(|this| match text {
                    Some(text) if text.is_empty() => this
                        .text_color(theme.muted_foreground)
                        .italic()
                        .child(cx.say("빈 문자열", "empty text")),
                    Some(text) => this.child(cut(&text, 20_000)),
                    None => this
                        .text_color(theme.muted_foreground)
                        .italic()
                        .child("NULL"),
                }),
        )
}

pub struct Rows {
    set: ResultSet,
    widths: Vec<Pixels>,
    table: FromTable,
    /// Sorting and filtering only make sense where another query follows.
    browsable: bool,
    grid: WeakEntity<Grid>,
    /// The column of the last right click. The menu itself only knows the row.
    menu_column: usize,
}

impl Rows {
    fn new(set: ResultSet, from_table: Option<FromTable>, grid: WeakEntity<Grid>) -> Self {
        let browsable = from_table.is_some();
        let table = from_table.unwrap_or_default();
        let widths = (0..set.columns.len())
            .map(|column| width(&set, column, table.key.contains(&set.columns[column].name)))
            .collect();
        Self {
            set,
            widths,
            browsable,
            table,
            grid,
            menu_column: 0,
        }
    }

    fn ask(&self, event: GridEvent, cx: &mut App) {
        self.grid.update(cx, |_, cx| cx.emit(event)).ok();
    }

    /// The row as one JSON object, numbers and JSON as they are.
    fn row_json(&self, row: usize) -> String {
        let fields = self.set.columns.iter().zip(&self.set.rows[row]);
        let fields = fields.map(|(column, cell)| {
            let value = match cell {
                Cell::Null => "null".to_owned(),
                Cell::Bool(_) | Cell::Int(_) | Cell::Float(_) => {
                    cell.text().unwrap_or_default().into_owned()
                }
                Cell::Json(json) => json.clone(),
                Cell::Text(text) => quoted(text),
                Cell::Bytes(_) => quoted(&cell.text().unwrap_or_default()),
            };
            format!("  {}: {value}", quoted(&column.name))
        });
        format!("{{\n{}\n}}", fields.collect::<Vec<_>>().join(",\n"))
    }
}

/// Mono characters are about this wide; others take the room of two.
fn text_width(text: &str) -> f32 {
    let widths = text.chars().take(CELL_CHARS);
    widths.map(|c| if c.is_ascii() { 7.6 } else { 13. }).sum()
}

fn width(set: &ResultSet, column: usize, is_key: bool) -> Pixels {
    let head = &set.columns[column];
    let type_name: String = head.type_name.chars().take(12).collect();
    let key = if is_key { 20. } else { 0. };
    let mut widest = text_width(&head.name) + text_width(&type_name) * 0.9 + 44. + key;
    for row in set.rows.iter().take(SAMPLE) {
        if let Some(text) = row[column].text() {
            widest = widest.max(text_width(&one_line(&text)) + 22.);
        }
    }
    px(widest.clamp(NARROWEST, WIDEST))
}

fn cut(text: &str, chars: usize) -> SharedString {
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", &text[..end]).into(),
        None => text.to_owned().into(),
    }
}

/// The value on a single line, no longer than a cell could ever show.
fn one_line(text: &str) -> SharedString {
    let text = cut(text, CELL_CHARS);
    if text.contains(['\n', '\r', '\t']) {
        text.replace("\r\n", "↵")
            .replace(['\n', '\r'], "↵")
            .replace('\t', " ")
            .into()
    } else {
        text
    }
}

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        // The first one counts the rows.
        self.set.columns.len() + 1
    }

    fn rows_count(&self, _: &App) -> usize {
        self.set.rows.len()
    }

    fn column(&self, index: usize, _: &App) -> Column {
        let Some(index) = index.checked_sub(1) else {
            let digits = count((self.table.skipped + self.set.rows.len()) as u64).len();
            return Column::new("#", "")
                .width(px(20. + 7.6 * digits.max(2) as f32))
                .fixed_left()
                .selectable(false)
                .movable(false)
                .resizable(false)
                .p_0();
        };
        let column = &self.set.columns[index];
        let mut shown = Column::new(index.to_string(), column.name.clone())
            .width(self.widths[index])
            .min_width(px(48.))
            .p_0();
        if self.browsable {
            shown = match &self.table.sort {
                Some(sort) if sort.column == column.name && sort.descending => shown.descending(),
                Some(sort) if sort.column == column.name => shown.ascending(),
                _ => shown.sortable(),
            };
        }
        shown
    }

    fn perform_sort(
        &mut self,
        index: usize,
        _: ColumnSort,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let Some(column) = index
            .checked_sub(1)
            .and_then(|index| self.set.columns.get(index))
        else {
            return;
        };
        // Up, down, and back to the order of the table.
        let next = match &self.table.sort {
            Some(sort) if sort.column == column.name && sort.descending => None,
            Some(sort) if sort.column == column.name => Some(Sort {
                descending: true,
                ..sort.clone()
            }),
            _ => Some(Sort {
                column: column.name.clone(),
                descending: false,
            }),
        };
        self.table.sort.clone_from(&next);
        self.ask(GridEvent::Sort(next), cx);
        // The table has just drawn an arrow of its own; put the right one there.
        cx.defer_in(window, |table, _, cx| table.refresh(cx));
    }

    fn render_th(
        &mut self,
        index: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(column) = index.checked_sub(1).map(|index| &self.set.columns[index]) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        h_flex()
            .size_full()
            .min_w_0()
            .px_2()
            .gap_1p5()
            .when(self.table.key.contains(&column.name), |this| {
                this.child(
                    icon(IconName::KeyRound)
                        .xsmall()
                        .text_color(theme.muted_foreground),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.foreground)
                    .font_weight(FontWeight::MEDIUM)
                    .child(column.name.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(column.type_name.clone()),
            )
            .into_any_element()
    }

    fn render_td(
        &mut self,
        row: usize,
        index: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let base = h_flex().size_full().min_w_0().px_2();
        let Some(index) = index.checked_sub(1) else {
            return base
                .id(("row-number", row))
                .test_support()
                .justify_end()
                .text_color(theme.muted_foreground)
                .child(count((self.table.skipped + row + 1) as u64))
                .on_click(cx.listener(move |table, _, _, cx| {
                    table.set_selected_cell(row, 1, cx);
                    cx.set_global(Details(true));
                }))
                .into_any_element();
        };
        let cell = &self.set.rows[row][index];
        let right = self.set.columns[index].is_number();
        base.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |table, _, _, _| table.delegate_mut().menu_column = index),
        )
        .when(right, |this| this.justify_end())
        .child(match cell.text() {
            None => div()
                .italic()
                .text_color(theme.muted_foreground.opacity(0.7))
                .child("NULL"),
            Some(text) => div().min_w_0().truncate().child(one_line(&text)),
        })
        .into_any_element()
    }

    fn cell_text(&self, row: usize, index: usize, _: &App) -> String {
        let cell = index.checked_sub(1).map(|index| &self.set.rows[row][index]);
        cell.and_then(|cell| Some(cell.text()?.into_owned()))
            .unwrap_or_default()
    }

    fn context_menu(
        &mut self,
        row: usize,
        mut menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let index = self.menu_column;
        let Some(cell) = self.set.rows.get(row).and_then(|row| row.get(index)) else {
            return menu;
        };
        let column = self.set.columns[index].name.clone();
        let copy = |text: String| {
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }
        };
        let text = cell.text().map(|text| text.into_owned());
        menu = menu
            .item(
                PopupMenuItem::new(cx.say("값 복사", "Copy value"))
                    .icon(icon(IconName::Copy))
                    .disabled(text.is_none())
                    .on_click(copy(text.clone().unwrap_or_default())),
            )
            .item(
                PopupMenuItem::new(cx.say("열 이름 복사", "Copy column name"))
                    .on_click(copy(column.clone())),
            )
            .item(
                PopupMenuItem::new(cx.say("행을 JSON으로 복사", "Copy row as JSON"))
                    .on_click(copy(self.row_json(row))),
            );
        if self.browsable {
            let filter = |test: Test| {
                let grid = self.grid.clone();
                let filter = Filter {
                    column: column.clone(),
                    test,
                    value: text.clone().unwrap_or_default(),
                };
                move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                    let filter = filter.clone();
                    grid.update(cx, |_, cx| cx.emit(GridEvent::Filter(filter)))
                        .ok();
                }
            };
            let (same, other) = match text {
                Some(_) => (Test::Is, Test::IsNot),
                None => (Test::IsNull, Test::IsNotNull),
            };
            menu = menu
                .separator()
                .item(
                    PopupMenuItem::new(cx.say("이 값만 보기", "Only this value"))
                        .icon(icon(IconName::FunnelPlus))
                        .on_click(filter(same)),
                )
                .item(
                    PopupMenuItem::new(cx.say("이 값 빼고 보기", "Without this value"))
                        .on_click(filter(other)),
                );
            for link in &self.table.links {
                if !link.columns.contains(&column) {
                    continue;
                }
                let cell_of = |name: &String| {
                    let index = self
                        .set
                        .columns
                        .iter()
                        .position(|column| column.name == *name)?;
                    Some(self.set.rows[row][index].clone())
                };
                let values: Option<Vec<_>> = link.columns.iter().map(cell_of).collect();
                let Some(values) = values.filter(|values| !values.contains(&Cell::Null)) else {
                    continue;
                };
                let (grid, link) = (self.grid.clone(), link.clone());
                let label = cx.say(
                    format!("{}에서 이 행 보기", link.other_table),
                    format!("Show it in {}", link.other_table),
                );
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .icon(icon(IconName::Link2))
                        .on_click(move |_, _, cx| {
                            let event = GridEvent::Follow(link.clone(), values.clone());
                            grid.update(cx, |_, cx| cx.emit(event)).ok();
                        }),
                );
            }
        }
        menu.separator().item(
            PopupMenuItem::new(cx.say("행 상세 보기", "Show row details"))
                .icon(icon(IconName::PanelRight))
                .on_click(|_, _, cx| cx.set_global(Details(true))),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .w_full()
            .h(rems(6.))
            .justify_center()
            .font_family(cx.theme().font_family.clone())
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(cx.say("행이 없습니다.", "No rows."))
    }
}

fn quoted(text: &str) -> String {
    let mut quoted = String::from('"');
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            c if (c as u32) < 0x20 => quoted.push_str(&format!("\\u{:04x}", c as u32)),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// JSON on several lines. Only space is added, so numbers and the order of the keys
/// stay exactly as the database has them.
fn pretty_json(json: &str) -> String {
    let mut pretty = String::with_capacity(json.len() * 2);
    let (mut depth, mut in_text, mut escaped) = (0usize, false, false);
    let mut chars = json.trim().chars().peekable();
    let line = |pretty: &mut String, depth: usize| {
        pretty.push('\n');
        pretty.push_str(&"  ".repeat(depth));
    };
    while let Some(c) = chars.next() {
        if in_text {
            pretty.push(c);
            (in_text, escaped) = (escaped || c != '"', !escaped && c == '\\');
            continue;
        }
        match c {
            '"' => {
                in_text = true;
                pretty.push(c);
            }
            '{' | '[' => {
                pretty.push(c);
                while chars.next_if(|c| c.is_whitespace()).is_some() {}
                match chars.next_if(|c| matches!(c, '}' | ']')) {
                    Some(end) => pretty.push(end),
                    None => {
                        depth += 1;
                        line(&mut pretty, depth);
                    }
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut pretty, depth);
                pretty.push(c);
            }
            ',' => {
                pretty.push(c);
                line(&mut pretty, depth);
            }
            ':' => pretty.push_str(": "),
            c if c.is_whitespace() => {}
            c => pretty.push(c),
        }
    }
    pretty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_json_only_adds_space() {
        let json =
            r#"{"b":12345678901234567890.10,"a":[1,{"t":"x, {\"y\": \\"}],"e":[ ],"n":null}"#;
        assert_eq!(
            pretty_json(json),
            r#"{
  "b": 12345678901234567890.10,
  "a": [
    1,
    {
      "t": "x, {\"y\": \\"
    }
  ],
  "e": [],
  "n": null
}"#
        );
    }
}
