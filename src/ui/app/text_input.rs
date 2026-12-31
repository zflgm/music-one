//! 设置页与顶部搜索框的文本输入实现。
//!
//! GPUI 0.3.0 没有内置输入框控件，文本输入需要应用自己实现
//! `EntityInputHandler` 并在绘制时通过 `window.handle_input` 注册输入处理器。
//! 这里同时负责：光标与选区绘制、点击定位光标、输入法预编辑（IME）展示与候选窗定位。
//! 设置页与搜索框共用同一个 `MusicApp` 输入处理器，按当前聚焦目标路由。

use std::ops::Range;

use gpui::{
    AnyElement, Bounds, Context, ElementInputHandler, EntityInputHandler, Pixels, Point,
    UTF16Selection, Window, canvas, div, point, prelude::*, px, rgb, rgba, size,
};

use super::search_box::SearchBox;
use super::settings_form::{
    SettingsField, SettingsForm, char_count, char_to_utf16, utf16_to_char,
};
use super::MusicApp;
use crate::ui::theme;

pub(super) const INPUT_TEXT_PADDING: f32 = 12.0;
const INPUT_FIELD_WIDTH: f32 = 560.0;
const INPUT_TEXT_WIDTH: f32 = INPUT_FIELD_WIDTH - INPUT_TEXT_PADDING * 2.0;
const INPUT_FONT_SIZE: f32 = 13.0;
const CARET_HEIGHT: f32 = 18.0;

/// 搜索框可见文本宽度估计（减去图标与快捷键提示）。
const SEARCH_TEXT_WIDTH: f32 = 190.0;
const SEARCH_FONT_SIZE: f32 = 12.5;
/// 弹层输入框宽度估计（用于横向滚动与 IME 候选窗定位）。
const MODAL_INPUT_PADDING: f32 = 12.0;
const MODAL_TEXT_WIDTH: f32 = 340.0;
const MODAL_FONT_SIZE: f32 = 13.0;

/// 单行输入框的近似字宽（不依赖字体测量，仅用于光标定位、横向滚动与 IME 候选窗）。
fn char_display_width(field: SettingsField, ch: char) -> f32 {
    if field == SettingsField::Password {
        return 7.4;
    }
    text_char_width(ch)
}

fn text_char_width(ch: char) -> f32 {
    if ch.is_ascii() {
        7.2
    } else if ch.is_whitespace() {
        3.8
    } else {
        13.2
    }
}

pub(super) fn display_prefix_width(field: SettingsField, display: &str, char_index: usize) -> f32 {
    display
        .chars()
        .take(char_index)
        .map(|ch| char_display_width(field, ch))
        .sum()
}

pub(super) fn text_prefix_width(display: &str, char_index: usize) -> f32 {
    display
        .chars()
        .take(char_index)
        .map(text_char_width)
        .sum()
}

/// 让光标保持在可见区域内所需的横向滚动距离（像素）。
pub(super) fn scroll_offset(field: SettingsField, display: &str, cursor: usize) -> f32 {
    let cursor = cursor.min(char_count(display));
    let cursor_x = display_prefix_width(field, display, cursor);
    let visible_limit = INPUT_TEXT_WIDTH - 2.0;
    if cursor_x > visible_limit {
        cursor_x - visible_limit
    } else {
        0.0
    }
}

pub(super) fn modal_scroll_offset(display: &str, cursor: usize) -> f32 {
    let cursor = cursor.min(char_count(display));
    let cursor_x = text_prefix_width(display, cursor);
    let visible_limit = MODAL_TEXT_WIDTH - 2.0;
    if cursor_x > visible_limit {
        cursor_x - visible_limit
    } else {
        0.0
    }
}

pub(super) fn search_scroll_offset(display: &str, cursor: usize) -> f32 {
    let cursor = cursor.min(char_count(display));
    let cursor_x = text_prefix_width(display, cursor);
    let visible_limit = SEARCH_TEXT_WIDTH - 2.0;
    if cursor_x > visible_limit {
        cursor_x - visible_limit
    } else {
        0.0
    }
}

/// 点击位置（相对文本起点，已含滚动偏移）映射到最近的字符边界。
pub(super) fn char_index_at_x(field: SettingsField, display: &str, x: f32) -> usize {
    char_index_at_x_with(display, x, |ch| char_display_width(field, ch))
}

pub(super) fn char_index_at_x_plain(display: &str, x: f32) -> usize {
    char_index_at_x_with(display, x, text_char_width)
}

fn char_index_at_x_with(display: &str, x: f32, width_of: impl Fn(char) -> f32) -> usize {
    if x <= 0.0 {
        return 0;
    }
    let mut acc = 0.0f32;
    for (index, ch) in display.chars().enumerate() {
        let width = width_of(ch);
        let center = acc + width / 2.0;
        if x < center {
            return index;
        }
        acc += width;
    }
    char_count(display)
}

fn caret_element(visible: bool) -> AnyElement {
    div()
        .flex_none()
        .w(px(1.5))
        .h(px(CARET_HEIGHT))
        .bg(if visible {
            rgb(theme::ACCENT())
        } else {
            rgba(0x00000000)
        })
        .into_any_element()
}

/// 绘制搜索框内部的文本、选区、输入法预编辑文本与光标。
pub(super) fn render_search_field_content(
    search: &SearchBox,
    focused: bool,
    cursor_visible: bool,
) -> AnyElement {
    let display = search.query.as_str();
    let edit = &search.edit;
    let scroll_x = search_scroll_offset(display, edit.cursor);

    let mut row = div()
        .flex()
        .items_center()
        .h_full()
        .whitespace_nowrap()
        .relative()
        .left(px(-scroll_x));

    if display.is_empty() {
        if focused {
            row = row.child(caret_element(cursor_visible));
        }
        return row
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_size(px(SEARCH_FONT_SIZE))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child("搜索歌曲、艺术家、专辑"),
            )
            .into_any_element();
    }

    let chars: Vec<char> = display.chars().collect();
    let len = chars.len();
    let cursor = edit.cursor.min(len);
    let selection = if focused {
        edit.selection()
            .map(|range| range.start.min(len)..range.end.min(len))
    } else {
        None
    };
    let marked = if focused {
        edit.marked
            .clone()
            .map(|range| range.start.min(len)..range.end.min(len))
            .filter(|range| !range.is_empty())
    } else {
        None
    };

    let mut boundaries = vec![0usize, len, cursor];
    if let Some(selection) = &selection {
        boundaries.push(selection.start);
        boundaries.push(selection.end);
    }
    if let Some(marked) = &marked {
        boundaries.push(marked.start);
        boundaries.push(marked.end);
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries.retain(|position| *position <= len);

    for (index, &position) in boundaries.iter().enumerate() {
        if focused && position == cursor {
            row = row.child(caret_element(cursor_visible));
        }
        let Some(&next) = boundaries.get(index + 1) else {
            break;
        };
        if next <= position {
            continue;
        }
        let segment: String = chars[position..next].iter().collect();
        let is_selected = selection
            .as_ref()
            .is_some_and(|range| position >= range.start && next <= range.end);
        let is_marked = marked
            .as_ref()
            .is_some_and(|range| position >= range.start && position < range.end);

        let mut segment_el = div()
            .flex_none()
            .whitespace_nowrap()
            .text_size(px(SEARCH_FONT_SIZE))
            .text_color(rgb(if is_marked {
                theme::ACCENT_SOFT()
            } else {
                theme::TEXT()
            }))
            .child(segment);
        if is_selected {
            segment_el = segment_el.bg(rgba(0xFA233B55));
        }
        if is_marked {
            segment_el = segment_el
                .border_b_1()
                .border_color(rgb(theme::ACCENT()));
        }
        row = row.child(segment_el);
    }
    row.into_any_element()
}

/// 绘制弹层输入框内容（歌单名、目录路径、弹层搜索）。
pub(super) fn render_modal_field_content(
    input: &SearchBox,
    placeholder: &str,
    focused: bool,
    cursor_visible: bool,
) -> AnyElement {
    let display = input.query.as_str();
    let edit = &input.edit;
    let scroll_x = modal_scroll_offset(display, edit.cursor);

    let mut row = div()
        .flex()
        .items_center()
        .h_full()
        .whitespace_nowrap()
        .relative()
        .left(px(-scroll_x));

    if display.is_empty() {
        if focused {
            row = row.child(caret_element(cursor_visible));
        }
        return row
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_size(px(MODAL_FONT_SIZE))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(placeholder.to_string()),
            )
            .into_any_element();
    }

    let chars: Vec<char> = display.chars().collect();
    let len = chars.len();
    let cursor = edit.cursor.min(len);
    let selection = if focused {
        edit.selection()
            .map(|range| range.start.min(len)..range.end.min(len))
    } else {
        None
    };
    let marked = if focused {
        edit.marked
            .clone()
            .map(|range| range.start.min(len)..range.end.min(len))
            .filter(|range| !range.is_empty())
    } else {
        None
    };

    let mut boundaries = vec![0usize, len, cursor];
    if let Some(selection) = &selection {
        boundaries.push(selection.start);
        boundaries.push(selection.end);
    }
    if let Some(marked) = &marked {
        boundaries.push(marked.start);
        boundaries.push(marked.end);
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries.retain(|position| *position <= len);

    for (index, &position) in boundaries.iter().enumerate() {
        if focused && position == cursor {
            row = row.child(caret_element(cursor_visible));
        }
        let Some(&next) = boundaries.get(index + 1) else {
            break;
        };
        if next <= position {
            continue;
        }
        let segment: String = chars[position..next].iter().collect();
        let is_selected = selection
            .as_ref()
            .is_some_and(|range| position >= range.start && next <= range.end);
        let is_marked = marked
            .as_ref()
            .is_some_and(|range| position >= range.start && position < range.end);
        let mut segment_el = div()
            .flex_none()
            .whitespace_nowrap()
            .text_size(px(MODAL_FONT_SIZE))
            .text_color(rgb(if is_marked {
                theme::ACCENT_SOFT()
            } else {
                theme::TEXT()
            }))
            .child(segment);
        if is_selected {
            segment_el = segment_el.bg(rgba(0xFA233B55));
        }
        if is_marked {
            segment_el = segment_el
                .border_b_1()
                .border_color(rgb(theme::ACCENT()));
        }
        row = row.child(segment_el);
    }
    row.into_any_element()
}

/// 绘制输入框内部的文本、选区、输入法预编辑文本与光标。
/// `cursor_visible` 由主界面闪烁计时器控制；隐藏时仍保留占位宽度，避免文字左右抖动。
pub(super) fn render_field_content(
    field: SettingsField,
    form: &SettingsForm,
    cursor_visible: bool,
) -> AnyElement {
    let focused = form.focused == Some(field);
    let display = form.display_value(field);
    let edit = form.edit(field);
    let scroll_x = scroll_offset(field, &display, edit.cursor);

    let mut row = div()
        .flex()
        .items_center()
        .h_full()
        .whitespace_nowrap()
        .relative()
        .left(px(-scroll_x));

    if display.is_empty() {
        if focused {
            row = row.child(caret_element(cursor_visible));
        }
        return row
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_size(px(INPUT_FONT_SIZE))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(form.placeholder(field)),
            )
            .into_any_element();
    }

    let chars: Vec<char> = display.chars().collect();
    let len = chars.len();
    let cursor = edit.cursor.min(len);
    // 光标与选区/预编辑只属于当前聚焦的字段；未聚焦的输入框不绘制也不闪烁。
    let selection = if focused {
        edit.selection()
            .map(|range| range.start.min(len)..range.end.min(len))
    } else {
        None
    };
    let marked = if focused {
        edit.marked
            .clone()
            .map(|range| range.start.min(len)..range.end.min(len))
            .filter(|range| !range.is_empty())
    } else {
        None
    };

    let mut boundaries = vec![0usize, len, cursor];
    if let Some(selection) = &selection {
        boundaries.push(selection.start);
        boundaries.push(selection.end);
    }
    if let Some(marked) = &marked {
        boundaries.push(marked.start);
        boundaries.push(marked.end);
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries.retain(|position| *position <= len);

    for (index, &position) in boundaries.iter().enumerate() {
        if focused && position == cursor {
            row = row.child(caret_element(cursor_visible));
        }
        let Some(&next) = boundaries.get(index + 1) else {
            break;
        };
        if next <= position {
            continue;
        }
        let segment: String = chars[position..next].iter().collect();
        let is_selected = selection
            .as_ref()
            .is_some_and(|range| position >= range.start && next <= range.end);
        let is_marked = marked
            .as_ref()
            .is_some_and(|range| position >= range.start && position < range.end);

        let mut segment_el = div()
            .flex_none()
            .whitespace_nowrap()
            .text_size(px(INPUT_FONT_SIZE))
            .text_color(rgb(if is_marked {
                theme::ACCENT_SOFT()
            } else {
                theme::TEXT()
            }))
            .child(segment);
        if is_selected {
            segment_el = segment_el.bg(rgba(0xFA233B55));
        }
        if is_marked {
            segment_el = segment_el
                .border_b_1()
                .border_color(rgb(theme::ACCENT()));
        }
        row = row.child(segment_el);
    }
    row.into_any_element()
}

fn notify_field_changed(
    app: &mut MusicApp,
    field: SettingsField,
    window: &mut Window,
    cx: &mut Context<MusicApp>,
) {
    app.reset_cursor_blink();
    let focus_handle = app.field_focus[field.index()].clone();
    window.notify_text_input_changed(&focus_handle);
    window.notify_text_selection_changed(&focus_handle);
    cx.notify();
}

fn notify_search_changed(app: &mut MusicApp, window: &mut Window, cx: &mut Context<MusicApp>) {
    app.reset_cursor_blink();
    app.refresh_search_results();
    window.notify_text_input_changed(&app.search_focus);
    window.notify_text_selection_changed(&app.search_focus);
    cx.notify();
}

fn notify_modal_input_changed(
    app: &mut MusicApp,
    window: &mut Window,
    cx: &mut Context<MusicApp>,
) {
    app.reset_cursor_blink();
    let focus = app.modal_input_focus.clone();
    window.notify_text_input_changed(&focus);
    window.notify_text_selection_changed(&focus);
    cx.notify();
}

impl EntityInputHandler for MusicApp {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        if self.modal_input_focused {
            let input = self.active_modal_input()?;
            let (text, adjusted) = input.text_for_utf16_range(range);
            *adjusted_range = Some(adjusted);
            return Some(text);
        }
        if self.search_focused {
            let (text, adjusted) = self.search_box.text_for_utf16_range(range);
            *adjusted_range = Some(adjusted);
            return Some(text);
        }
        let field = self.settings_form.focused?;
        let (text, adjusted) = self.settings_form.text_for_utf16_range(field, range);
        *adjusted_range = Some(adjusted);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.modal_input_focused {
            let input = self.active_modal_input()?;
            let (range, reversed) = input.selection_utf16();
            return Some(UTF16Selection { range, reversed });
        }
        if self.search_focused {
            let (range, reversed) = self.search_box.selection_utf16();
            return Some(UTF16Selection { range, reversed });
        }
        let field = self.settings_form.focused?;
        let (range, reversed) = self.settings_form.selection_utf16(field);
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        if self.modal_input_focused {
            return self.active_modal_input()?.marked_range_utf16();
        }
        if self.search_focused {
            return self.search_box.marked_range_utf16();
        }
        self.settings_form
            .focused
            .and_then(|field| self.settings_form.marked_range_utf16(field))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_input_focused {
            if let Some(input) = self.active_modal_input_mut() {
                input.unmark();
            }
            notify_modal_input_changed(self, window, cx);
            return;
        }
        if self.search_focused {
            self.search_box.unmark();
            self.reset_cursor_blink();
            window.notify_text_selection_changed(&self.search_focus);
            cx.notify();
            return;
        }
        let Some(field) = self.settings_form.focused else {
            return;
        };
        self.settings_form.unmark(field);
        self.reset_cursor_blink();
        let focus_handle = self.field_focus[field.index()].clone();
        window.notify_text_selection_changed(&focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        replacement_range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_input_focused {
            let changed = self
                .active_modal_input_mut()
                .is_some_and(|input| input.replace_utf16_range(replacement_range, text));
            let _ = changed;
            notify_modal_input_changed(self, window, cx);
            return;
        }
        if self.search_focused {
            self.search_box.replace_utf16_range(replacement_range, text);
            notify_search_changed(self, window, cx);
            return;
        }
        let Some(field) = self.settings_form.focused else {
            return;
        };
        self.settings_form
            .replace_text_utf16(field, replacement_range, text);
        notify_field_changed(self, field, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_input_focused {
            if let Some(input) = self.active_modal_input_mut() {
                input.replace_and_mark_utf16(range, new_text, new_selected_range);
            }
            notify_modal_input_changed(self, window, cx);
            return;
        }
        if self.search_focused {
            self.search_box
                .replace_and_mark_utf16(range, new_text, new_selected_range);
            notify_search_changed(self, window, cx);
            return;
        }
        let Some(field) = self.settings_form.focused else {
            return;
        };
        self.settings_form
            .replace_and_mark_utf16(field, range, new_text, new_selected_range);
        notify_field_changed(self, field, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.modal_input_focused {
            let input = self.active_modal_input()?;
            let char_index = utf16_to_char(&input.query, range.start).min(input.char_len());
            let prefix = text_prefix_width(&input.query, char_index);
            let scroll = modal_scroll_offset(&input.query, input.edit.cursor);
            let origin = point(
                element_bounds.origin.x + px(MODAL_INPUT_PADDING + prefix - scroll),
                element_bounds.origin.y + (element_bounds.size.height - px(CARET_HEIGHT)) / 2.0,
            );
            return Some(Bounds {
                origin,
                size: size(px(1.5), px(CARET_HEIGHT)),
            });
        }
        if self.search_focused {
            let char_index = utf16_to_char(&self.search_box.query, range.start)
                .min(self.search_box.char_len());
            let prefix = text_prefix_width(&self.search_box.query, char_index);
            let scroll = search_scroll_offset(&self.search_box.query, self.search_box.edit.cursor);
            let origin = point(
                element_bounds.origin.x + px(prefix - scroll),
                element_bounds.origin.y + (element_bounds.size.height - px(CARET_HEIGHT)) / 2.0,
            );
            return Some(Bounds {
                origin,
                size: size(px(1.5), px(CARET_HEIGHT)),
            });
        }
        let field = self.settings_form.focused?;
        let value = self.settings_form.value(field);
        let display = self.settings_form.display_value(field);
        let char_index = utf16_to_char(value, range.start).min(char_count(&display));
        let prefix = display_prefix_width(field, &display, char_index);
        let scroll = scroll_offset(field, &display, self.settings_form.edit(field).cursor);
        let origin = point(
            element_bounds.origin.x + px(INPUT_TEXT_PADDING + prefix - scroll),
            element_bounds.origin.y + (element_bounds.size.height - px(CARET_HEIGHT)) / 2.0,
        );
        Some(Bounds {
            origin,
            size: size(px(1.5), px(CARET_HEIGHT)),
        })
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self.modal_input_focused {
            let bounds = self.modal_input_bounds.borrow().clone()?;
            let input = self.active_modal_input()?;
            let display = &input.query;
            let scroll = modal_scroll_offset(display, input.edit.cursor);
            let local_x = (point.x - bounds.origin.x).as_f32() - MODAL_INPUT_PADDING + scroll;
            let char_index = char_index_at_x_plain(display, local_x).min(input.char_len());
            return Some(char_to_utf16(display, char_index));
        }
        if self.search_focused {
            let bounds = self.search_bounds.borrow().clone()?;
            let display = &self.search_box.query;
            let scroll = search_scroll_offset(display, self.search_box.edit.cursor);
            let local_x = (point.x - bounds.origin.x).as_f32() + scroll;
            let char_index = char_index_at_x_plain(display, local_x)
                .min(self.search_box.char_len());
            return Some(char_to_utf16(display, char_index));
        }
        let field = self.settings_form.focused?;
        let bounds = self.field_bounds[field.index()].borrow().clone()?;
        let display = self.settings_form.display_value(field);
        let scroll = scroll_offset(field, &display, self.settings_form.edit(field).cursor);
        let local_x = (point.x - bounds.origin.x).as_f32() - INPUT_TEXT_PADDING + scroll;
        let char_index = char_index_at_x(field, &display, local_x);
        let value = self.settings_form.value(field);
        Some(char_to_utf16(value, char_index.min(char_count(value))))
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        // 搜索框与弹层输入需要平台输入法组合（支持中文）；设置页三个字段只填 ASCII，关闭 IME 组合。
        self.search_focused || self.modal_input_focused
    }
}

/// 输入框的隐藏画布：记录输入框边界，并向 GPUI 注册当前焦点框的输入处理器（IME/字符输入）。
pub(super) fn register_input_canvas(
    app: &MusicApp,
    field: SettingsField,
    cx: &mut Context<MusicApp>,
) -> AnyElement {
    let focus_handle = app.field_focus[field.index()].clone();
    let bounds_slot = app.field_bounds[field.index()].clone();
    let entity = cx.entity();
    canvas(|_, _, _| {}, move |bounds, _, window, cx| {
        *bounds_slot.borrow_mut() = Some(bounds);
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, entity.clone()),
            cx,
        );
    })
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// 弹层输入框的输入画布：记录边界并向 GPUI 注册弹层焦点框的输入处理器。
pub(super) fn register_modal_input_canvas(
    app: &MusicApp,
    cx: &mut Context<MusicApp>,
) -> AnyElement {
    let focus_handle = app.modal_input_focus.clone();
    let bounds_slot = app.modal_input_bounds.clone();
    let entity = cx.entity();
    canvas(|_, _, _| {}, move |bounds, _, window, cx| {
        *bounds_slot.borrow_mut() = Some(bounds);
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, entity.clone()),
            cx,
        );
    })
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// 搜索框的输入画布：注册到搜索框自己的 FocusHandle。
pub(super) fn register_search_input_canvas(app: &MusicApp, cx: &mut Context<MusicApp>) -> AnyElement {
    let focus_handle = app.search_focus.clone();
    let bounds_slot = app.search_bounds.clone();
    let entity = cx.entity();
    canvas(|_, _, _| {}, move |bounds, _, window, cx| {
        *bounds_slot.borrow_mut() = Some(bounds);
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, entity.clone()),
            cx,
        );
    })
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}
