//! 设置页表单的纯数据状态（不依赖 GPUI，便于单测）。
//!
//! 每个输入框维护独立的编辑状态：光标、选区锚点与输入法预编辑（marked）范围。
//! 所有位置使用「字符索引」（Unicode 标量个数）；与 GPUI 交互的 UTF-16 范围在
//! 本模块边界处转换。

use std::ops::Range;

use crate::core::config::NavidromeConfig;

const MAX_SERVER_URL_CHARS: usize = 2048;
const MAX_USERNAME_CHARS: usize = 256;
const MAX_PASSWORD_CHARS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SettingsField {
    ServerUrl,
    Username,
    Password,
}

impl SettingsField {
    #[allow(dead_code)]
    pub const ALL: [SettingsField; 3] = [
        SettingsField::ServerUrl,
        SettingsField::Username,
        SettingsField::Password,
    ];

    pub fn index(self) -> usize {
        match self {
            SettingsField::ServerUrl => 0,
            SettingsField::Username => 1,
            SettingsField::Password => 2,
        }
    }

    pub fn element_id(self) -> &'static str {
        match self {
            SettingsField::ServerUrl => "settings-server-url",
            SettingsField::Username => "settings-username",
            SettingsField::Password => "settings-password",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SettingsField::ServerUrl => "服务器地址",
            SettingsField::Username => "用户名",
            SettingsField::Password => "密码",
        }
    }

    pub fn next(self) -> Self {
        match self {
            SettingsField::ServerUrl => SettingsField::Username,
            SettingsField::Username => SettingsField::Password,
            SettingsField::Password => SettingsField::ServerUrl,
        }
    }

    pub fn previous(self) -> Self {
        match self {
            SettingsField::ServerUrl => SettingsField::Password,
            SettingsField::Username => SettingsField::ServerUrl,
            SettingsField::Password => SettingsField::Username,
        }
    }
}

fn field_limit(field: SettingsField) -> usize {
    match field {
        SettingsField::ServerUrl => MAX_SERVER_URL_CHARS,
        SettingsField::Username => MAX_USERNAME_CHARS,
        SettingsField::Password => MAX_PASSWORD_CHARS,
    }
}

pub(super) fn char_count(text: &str) -> usize {
    text.chars().count()
}

pub(super) fn char_to_utf16(text: &str, char_index: usize) -> usize {
    text.chars().take(char_index).map(char::len_utf16).sum()
}

pub(super) fn utf16_to_char(text: &str, utf16_index: usize) -> usize {
    let mut utf16 = 0;
    for (index, ch) in text.chars().enumerate() {
        if utf16 >= utf16_index {
            return index;
        }
        let width = ch.len_utf16();
        if utf16 + width > utf16_index {
            return index;
        }
        utf16 += width;
    }
    char_count(text)
}

fn char_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

fn slice_chars(text: &str, range: Range<usize>) -> String {
    let total = char_count(text);
    let start = range.start.min(total);
    let end = range.end.max(start).min(total);
    text.chars().skip(start).take(end - start).collect()
}

fn word_left_boundary(chars: &[char], cursor: usize) -> usize {
    let mut index = cursor.min(chars.len());
    while index > 0 && chars[index - 1].is_whitespace() {
        index -= 1;
    }
    while index > 0 && !chars[index - 1].is_whitespace() {
        index -= 1;
    }
    index
}

fn word_right_boundary(chars: &[char], cursor: usize) -> usize {
    let mut index = cursor.min(chars.len());
    while index < chars.len() && chars[index].is_whitespace() {
        index += 1;
    }
    while index < chars.len() && !chars[index].is_whitespace() {
        index += 1;
    }
    index
}

/// 单个输入框的编辑状态，位置均为字符索引。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct FieldEditState {
    pub cursor: usize,
    pub anchor: usize,
    /// 输入法正在组合（预编辑）的文本范围。
    pub marked: Option<Range<usize>>,
}

impl FieldEditState {
    fn at_end(len: usize) -> Self {
        Self {
            cursor: len,
            anchor: len,
            marked: None,
        }
    }

    /// 规范化后的选区（start..end）；没有选中文本时为 None。
    pub fn selection(&self) -> Option<Range<usize>> {
        if self.anchor == self.cursor {
            None
        } else if self.anchor < self.cursor {
            Some(self.anchor..self.cursor)
        } else {
            Some(self.cursor..self.anchor)
        }
    }

    /// 下一次文本输入/粘贴/输入法提交应当替换的范围。
    pub fn range_to_replace(&self) -> Range<usize> {
        if let Some(marked) = &self.marked {
            marked.clone()
        } else if let Some(selection) = self.selection() {
            selection
        } else {
            self.cursor..self.cursor
        }
    }
}

pub(super) struct SettingsForm {
    pub server_url: String,
    pub username: String,
    /// 本次新输入的密码；留空表示沿用已保存的密码。
    pub password: String,
    /// 从 DPAPI 凭据文件解密出来的密码，仅保存在内存中。
    pub saved_password: Option<String>,
    pub focused: Option<SettingsField>,
    edits: [FieldEditState; 3],
}

impl SettingsForm {
    pub fn new(config: &NavidromeConfig, saved_password: Option<String>) -> Self {
        let saved_password = saved_password.filter(|password| !password.is_empty());
        let server_url = config.server_url.clone();
        let username = config.username.clone();
        let edits = [
            FieldEditState::at_end(char_count(&server_url)),
            FieldEditState::at_end(char_count(&username)),
            FieldEditState::at_end(0),
        ];
        Self {
            server_url,
            username,
            password: String::new(),
            saved_password,
            focused: None,
            edits,
        }
    }

    pub fn value(&self, field: SettingsField) -> &str {
        match field {
            SettingsField::ServerUrl => &self.server_url,
            SettingsField::Username => &self.username,
            SettingsField::Password => &self.password,
        }
    }

    fn value_mut(&mut self, field: SettingsField) -> &mut String {
        match field {
            SettingsField::ServerUrl => &mut self.server_url,
            SettingsField::Username => &mut self.username,
            SettingsField::Password => &mut self.password,
        }
    }

    pub fn char_len(&self, field: SettingsField) -> usize {
        char_count(self.value(field))
    }

    pub fn edit(&self, field: SettingsField) -> &FieldEditState {
        &self.edits[field.index()]
    }

    pub fn has_saved_password(&self) -> bool {
        self.saved_password.is_some()
    }

    /// 实际用于连接/保存的密码：优先本次输入，否则沿用已保存密码。
    pub fn effective_password(&self) -> Option<String> {
        if !self.password.is_empty() {
            Some(self.password.clone())
        } else {
            self.saved_password.clone()
        }
    }

    pub fn display_value(&self, field: SettingsField) -> String {
        match field {
            SettingsField::Password => {
                if self.password.is_empty() {
                    String::new()
                } else {
                    "•".repeat(self.password.chars().count())
                }
            }
            other => self.value(other).to_string(),
        }
    }

    pub fn placeholder(&self, field: SettingsField) -> &'static str {
        match field {
            SettingsField::ServerUrl => "http://navidrome.example.com:4533",
            SettingsField::Username => "Navidrome 用户名",
            SettingsField::Password => {
                if self.has_saved_password() {
                    "已保存密码，留空保持不变"
                } else {
                    "Navidrome 密码"
                }
            }
        }
    }

    // ---------- 焦点 ----------

    /// 通过 Tab / 点击聚焦到某个输入框；切换字段时光标移到末尾并清空选区。
    pub fn focus(&mut self, field: SettingsField) {
        if self.focused != Some(field) {
            if let Some(previous) = self.focused {
                self.edits[previous.index()].marked = None;
            }
            self.focused = Some(field);
            self.reset_to_end(field);
        }
    }

    pub fn blur(&mut self) {
        if let Some(previous) = self.focused {
            self.edits[previous.index()].marked = None;
        }
        self.focused = None;
    }

    fn reset_to_end(&mut self, field: SettingsField) {
        let len = self.char_len(field);
        self.edits[field.index()] = FieldEditState::at_end(len);
    }

    /// 由程序写入字段值（如地址规范化、外部重置），并把光标放到末尾。
    pub fn set_value(&mut self, field: SettingsField, value: impl Into<String>) {
        *self.value_mut(field) = value.into();
        self.reset_to_end(field);
    }

    // ---------- 选区与光标 ----------

    pub fn select_all(&mut self, field: SettingsField) {
        let len = self.char_len(field);
        let edit = &mut self.edits[field.index()];
        edit.anchor = 0;
        edit.cursor = len;
        edit.marked = None;
    }

    pub fn selected_text(&self, field: SettingsField) -> Option<String> {
        let selection = self.edits[field.index()].selection()?;
        Some(slice_chars(self.value(field), selection))
    }

    pub fn set_cursor_from_click(&mut self, field: SettingsField, cursor: usize, extend_selection: bool) {
        let len = self.char_len(field);
        let cursor = cursor.min(len);
        let edit = &mut self.edits[field.index()];
        edit.cursor = cursor;
        if !extend_selection {
            edit.anchor = cursor;
        }
        edit.marked = None;
    }

    pub fn move_left(&mut self, field: SettingsField, extend_selection: bool, by_word: bool) -> bool {
        let total = self.char_len(field);
        let chars: Vec<char> = self.value(field).chars().collect();
        let edit = &mut self.edits[field.index()];
        let current = edit.cursor.min(total);
        let selection = edit.selection();
        let target = if !extend_selection {
            if let Some(selection) = selection {
                selection.start
            } else if by_word {
                word_left_boundary(&chars, current)
            } else {
                current.saturating_sub(1)
            }
        } else if by_word {
            word_left_boundary(&chars, current)
        } else {
            current.saturating_sub(1)
        };
        let changed = target != edit.cursor || edit.anchor != edit.anchor_for_move(extend_selection, target);
        edit.cursor = target;
        if !extend_selection {
            edit.anchor = target;
        }
        edit.marked = None;
        changed
    }

    pub fn move_right(&mut self, field: SettingsField, extend_selection: bool, by_word: bool) -> bool {
        let total = self.char_len(field);
        let chars: Vec<char> = self.value(field).chars().collect();
        let edit = &mut self.edits[field.index()];
        let current = edit.cursor.min(total);
        let selection = edit.selection();
        let target = if !extend_selection {
            if let Some(selection) = selection {
                selection.end
            } else if by_word {
                word_right_boundary(&chars, current)
            } else {
                (current + 1).min(total)
            }
        } else if by_word {
            word_right_boundary(&chars, current)
        } else {
            (current + 1).min(total)
        };
        let changed = target != edit.cursor || edit.anchor != edit.anchor_for_move(extend_selection, target);
        edit.cursor = target;
        if !extend_selection {
            edit.anchor = target;
        }
        edit.marked = None;
        changed
    }

    pub fn move_home(&mut self, field: SettingsField, extend_selection: bool) -> bool {
        let edit = &mut self.edits[field.index()];
        let target = 0;
        let changed = edit.cursor != target || edit.anchor != edit.anchor_for_move(extend_selection, target);
        edit.cursor = target;
        if !extend_selection {
            edit.anchor = target;
        }
        edit.marked = None;
        changed
    }

    pub fn move_end(&mut self, field: SettingsField, extend_selection: bool) -> bool {
        let total = self.char_len(field);
        let edit = &mut self.edits[field.index()];
        let target = total;
        let changed = edit.cursor != target || edit.anchor != edit.anchor_for_move(extend_selection, target);
        edit.cursor = target;
        if !extend_selection {
            edit.anchor = target;
        }
        edit.marked = None;
        changed
    }

    // ---------- 文本修改 ----------

    /// 在光标/选区处插入可打印文本（用于测试与粘贴），自动过滤控制字符并限制长度。
    pub fn insert_text(&mut self, field: SettingsField, text: &str) -> bool {
        let range = self.edits[field.index()].range_to_replace();
        self.replace_range(field, range, text)
    }

    /// 粘贴多行文本时把换行与制表符转成空格，保持单行输入框整洁。
    pub fn paste_text(&mut self, field: SettingsField, text: &str) -> bool {
        // 先把 Windows 风格的 \r\n 合并成一个换行，再把换行与制表符转成空格。
        let normalized = text.replace("\r\n", "\n");
        let single_line: String = normalized
            .chars()
            .map(|ch| match ch {
                '\r' | '\n' | '\t' => ' ',
                other => other,
            })
            .filter(|ch| !ch.is_control())
            .collect();
        self.insert_text(field, &single_line)
    }

    /// 用 `text` 替换字符范围 `range`，光标与选区锚点落在插入文本末尾。
    pub fn replace_range(&mut self, field: SettingsField, range: Range<usize>, text: &str) -> bool {
        let limit = field_limit(field);
        let current_len = self.char_len(field);
        let start = range.start.min(current_len);
        let end = range.end.max(start).min(current_len);
        let capacity = limit.saturating_sub(current_len - (end - start));

        let mut inserted = String::new();
        let mut inserted_count = 0usize;
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            if inserted_count >= capacity {
                break;
            }
            inserted.push(ch);
            inserted_count += 1;
        }

        let value_changed = start != end || inserted_count > 0;
        if value_changed {
            let value = self.value_mut(field);
            let start_byte = char_to_byte(value, start);
            let end_byte = char_to_byte(value, end);
            value.replace_range(start_byte..end_byte, &inserted);
        }
        let cursor = start + inserted_count;
        let edit = &mut self.edits[field.index()];
        edit.cursor = cursor;
        edit.anchor = cursor;
        edit.marked = None;
        value_changed
    }

    #[cfg(test)]
    pub fn backspace(&mut self, field: SettingsField) -> bool {
        self.delete_backward(field, false)
    }

    pub fn delete_backward(&mut self, field: SettingsField, by_word: bool) -> bool {
        if let Some(selection) = self.edits[field.index()].selection() {
            return self.replace_range(field, selection, "");
        }
        let total = self.char_len(field);
        let cursor = self.edits[field.index()].cursor.min(total);
        if cursor == 0 {
            return false;
        }
        let start = if by_word {
            let chars: Vec<char> = self.value(field).chars().collect();
            word_left_boundary(&chars, cursor)
        } else {
            cursor - 1
        };
        self.replace_range(field, start..cursor, "")
    }

    pub fn delete_forward(&mut self, field: SettingsField, by_word: bool) -> bool {
        if let Some(selection) = self.edits[field.index()].selection() {
            return self.replace_range(field, selection, "");
        }
        let total = self.char_len(field);
        let cursor = self.edits[field.index()].cursor.min(total);
        if cursor >= total {
            return false;
        }
        let end = if by_word {
            let chars: Vec<char> = self.value(field).chars().collect();
            word_right_boundary(&chars, cursor)
        } else {
            cursor + 1
        };
        self.replace_range(field, cursor..end, "")
    }

    pub fn delete_selection(&mut self, field: SettingsField) -> bool {
        if let Some(selection) = self.edits[field.index()].selection() {
            self.replace_range(field, selection, "")
        } else {
            false
        }
    }

    /// 剪切当前选区：返回被剪切的文本并从输入框删除。
    pub fn cut_selection(&mut self, field: SettingsField) -> Option<String> {
        let text = self.selected_text(field)?;
        self.delete_selection(field);
        Some(text)
    }

    /// 保存成功后把新密码转入“已保存”状态并清空输入框。
    pub fn mark_password_saved(&mut self) {
        if !self.password.is_empty() {
            self.saved_password = Some(std::mem::take(&mut self.password));
        }
        self.reset_to_end(SettingsField::Password);
    }

    // ---------- UTF-16 接口（对接 GPUI / 输入法） ----------

    pub fn selection_utf16(&self, field: SettingsField) -> (Range<usize>, bool) {
        let edit = self.edit(field);
        let value = self.value(field);
        if let Some(selection) = edit.selection() {
            let range = char_to_utf16(value, selection.start)..char_to_utf16(value, selection.end);
            (range, edit.cursor < edit.anchor)
        } else {
            let cursor = char_to_utf16(value, edit.cursor.min(self.char_len(field)));
            (cursor..cursor, false)
        }
    }

    pub fn marked_range_utf16(&self, field: SettingsField) -> Option<Range<usize>> {
        let marked = self.edit(field).marked.clone()?;
        let value = self.value(field);
        Some(char_to_utf16(value, marked.start)..char_to_utf16(value, marked.end))
    }

    pub fn text_for_utf16_range(&self, field: SettingsField, range: Range<usize>) -> (String, Range<usize>) {
        let value = self.value(field);
        let total = value.encode_utf16().count();
        let start = range.start.min(total);
        let end = range.end.max(start).min(total);
        let char_range = utf16_to_char(value, start)..utf16_to_char(value, end);
        (slice_chars(value, char_range), start..end)
    }

    fn utf16_range_to_char_range(&self, field: SettingsField, range: Range<usize>) -> Range<usize> {
        let value = self.value(field);
        let start = utf16_to_char(value, range.start);
        let end = utf16_to_char(value, range.end.max(range.start));
        start..end.max(start)
    }

    /// 替换平台文本输入（WM_CHAR、输入法提交、粘贴）给出的范围；None 表示当前选区/预编辑范围。
    pub fn replace_text_utf16(&mut self, field: SettingsField, range: Option<Range<usize>>, text: &str) -> bool {
        let char_range = match range {
            Some(range) => self.utf16_range_to_char_range(field, range),
            None => self.edits[field.index()].range_to_replace(),
        };
        self.replace_range(field, char_range, text)
    }

    pub fn unmark(&mut self, field: SettingsField) {
        self.edits[field.index()].marked = None;
    }

    /// 输入法组合更新：把 `new_text` 写入并标记为预编辑文本，选区相对 `new_text` 计算。
    pub fn replace_and_mark_utf16(
        &mut self,
        field: SettingsField,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_utf16: Option<Range<usize>>,
    ) -> bool {
        let char_range = match range {
            Some(range) => self.utf16_range_to_char_range(field, range),
            None => self.edits[field.index()].range_to_replace(),
        };
        let limit = field_limit(field);
        let current_len = self.char_len(field);
        let start = char_range.start.min(current_len);
        let end = char_range.end.max(start).min(current_len);
        let capacity = limit.saturating_sub(current_len - (end - start));

        let mut inserted = String::new();
        let mut inserted_count = 0usize;
        for ch in new_text.chars() {
            if ch.is_control() {
                continue;
            }
            if inserted_count >= capacity {
                break;
            }
            inserted.push(ch);
            inserted_count += 1;
        }

        let value_changed = start != end || inserted_count > 0;
        if value_changed {
            let value = self.value_mut(field);
            let start_byte = char_to_byte(value, start);
            let end_byte = char_to_byte(value, end);
            value.replace_range(start_byte..end_byte, &inserted);
        }

        let edit = &mut self.edits[field.index()];
        if inserted_count == 0 {
            edit.cursor = start;
            edit.anchor = start;
            edit.marked = None;
            return value_changed;
        }
        let (caret_start, caret_end) = match new_selected_utf16 {
            Some(relative) => {
                let relative_start = utf16_to_char(&inserted, relative.start).min(inserted_count);
                let relative_end = utf16_to_char(&inserted, relative.end.max(relative.start)).min(inserted_count);
                (start + relative_start, start + relative_end)
            }
            None => (start + inserted_count, start + inserted_count),
        };
        edit.marked = Some(start..start + inserted_count);
        edit.anchor = caret_start;
        edit.cursor = caret_end;
        value_changed
    }
}

impl FieldEditState {
    /// 移动光标后希望锚点保持的值：扩展选区时保留原锚点，否则与光标一致。
    fn anchor_for_move(&self, extend_selection: bool, target: usize) -> usize {
        if extend_selection { self.anchor } else { target }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_form() -> SettingsForm {
        let config = NavidromeConfig {
            server_url: "http://nas:4533".into(),
            username: "demo".into(),
        };
        SettingsForm::new(&config, Some("old-secret".into()))
    }

    #[test]
    fn input_masking_password_and_saved_fallback() {
        let mut form = test_form();
        assert_eq!(form.server_url, "http://nas:4533");
        assert_eq!(form.username, "demo");
        assert_eq!(form.display_value(SettingsField::Password), "");
        assert_eq!(
            form.placeholder(SettingsField::Password),
            "已保存密码，留空保持不变"
        );
        assert_eq!(form.effective_password().as_deref(), Some("old-secret"));

        form.insert_text(SettingsField::Password, "新密a");
        assert_eq!(form.display_value(SettingsField::Password), "•••");
        assert_eq!(form.effective_password().as_deref(), Some("新密a"));
        form.backspace(SettingsField::Password);
        assert_eq!(form.display_value(SettingsField::Password), "••");
        form.insert_text(SettingsField::Password, "\n\t");
        assert_eq!(form.password, "新密");

        form.mark_password_saved();
        assert_eq!(form.password, "");
        assert_eq!(form.effective_password().as_deref(), Some("新密"));
    }

    #[test]
    fn insert_filters_control_chars_and_limits_length() {
        let mut form = test_form();
        form.set_value(SettingsField::Username, "");
        form.insert_text(SettingsField::Username, "a\nb\tc");
        assert_eq!(form.username, "abc");
        let long = "x".repeat(MAX_USERNAME_CHARS + 10);
        form.insert_text(SettingsField::Username, &long);
        assert_eq!(form.username.chars().count(), MAX_USERNAME_CHARS);
    }

    #[test]
    fn field_cycle_is_reversible() {
        for field in SettingsField::ALL {
            assert_eq!(field.next().previous(), field);
            assert_eq!(field.previous().next(), field);
        }
        assert_eq!(SettingsField::Password.next(), SettingsField::ServerUrl);
    }

    #[test]
    fn select_all_replace_and_cut() {
        let mut form = test_form();
        form.focus(SettingsField::ServerUrl);
        form.select_all(SettingsField::ServerUrl);
        assert_eq!(
            form.selected_text(SettingsField::ServerUrl).as_deref(),
            Some("http://nas:4533")
        );
        assert!(form.insert_text(SettingsField::ServerUrl, "http://new:4533"));
        assert_eq!(form.server_url, "http://new:4533");
        assert_eq!(form.edit(SettingsField::ServerUrl).cursor, 15);

        form.select_all(SettingsField::ServerUrl);
        assert_eq!(form.cut_selection(SettingsField::ServerUrl).as_deref(), Some("http://new:4533"));
        assert_eq!(form.server_url, "");
        assert_eq!(form.edit(SettingsField::ServerUrl).cursor, 0);
    }

    #[test]
    fn cursor_movement_selection_and_delete() {
        let mut form = test_form();
        form.focus(SettingsField::Username);
        assert_eq!(form.edit(SettingsField::Username).cursor, 4);
        assert!(form.move_left(SettingsField::Username, false, false));
        assert!(form.backspace(SettingsField::Username));
        assert_eq!(form.username, "deo");
        assert_eq!(form.edit(SettingsField::Username).cursor, 2);
        assert!(form.delete_forward(SettingsField::Username, false));
        assert_eq!(form.username, "de");
        assert!(!form.delete_forward(SettingsField::Username, false));

        assert!(form.move_home(SettingsField::Username, false));
        assert!(form.delete_forward(SettingsField::Username, false));
        assert_eq!(form.username, "e");

        assert!(form.move_end(SettingsField::Username, false));
        assert!(form.move_left(SettingsField::Username, true, false));
        assert_eq!(form.edit(SettingsField::Username).selection(), Some(0..1));
        assert!(form.delete_selection(SettingsField::Username));
        assert_eq!(form.username, "");
        assert!(!form.move_left(SettingsField::Username, false, false));
        assert!(!form.move_right(SettingsField::Username, false, false));
    }

    #[test]
    fn paste_normalizes_multiline_and_replaces_selection() {
        let mut form = test_form();
        form.focus(SettingsField::Username);
        form.select_all(SettingsField::Username);
        assert!(form.paste_text(SettingsField::Username, "first\r\nsecond\tthird\nfourth"));
        assert_eq!(form.username, "first second third fourth");
        assert_eq!(form.edit(SettingsField::Username).cursor, form.username.chars().count());
    }

    #[test]
    fn utf16_conversion_handles_cjk_and_emoji() {
        let text = "a中😀b";
        assert_eq!(char_count(text), 4);
        assert_eq!(text.encode_utf16().count(), 5);
        assert_eq!(char_to_utf16(text, 2), 2);
        assert_eq!(utf16_to_char(text, 2), 2);
        assert_eq!(utf16_to_char(text, 3), 2); // 落在代理对中间时回到字符开头
        assert_eq!(utf16_to_char(text, 4), 3);
        assert_eq!(utf16_to_char(text, 99), 4);

        let mut form = test_form();
        form.set_value(SettingsField::Username, text);
        form.select_all(SettingsField::Username);
        assert_eq!(form.selection_utf16(SettingsField::Username), (0..5, false));
        assert_eq!(form.text_for_utf16_range(SettingsField::Username, 1..2).0, "中");
    }

    #[test]
    fn ime_composition_marks_and_commits() {
        let mut form = test_form();
        form.focus(SettingsField::Username);
        assert!(form.replace_and_mark_utf16(SettingsField::Username, None, "ni", Some(2..2)));
        assert_eq!(form.username, "demoni");
        assert_eq!(form.edit(SettingsField::Username).marked, Some(4..6));
        assert_eq!(form.edit(SettingsField::Username).cursor, 6);
        assert_eq!(form.marked_range_utf16(SettingsField::Username), Some(4..6));

        // 输入法提交：替换 marked 范围为最终汉字。
        assert!(form.replace_text_utf16(SettingsField::Username, None, "你"));
        assert_eq!(form.username, "demo你");
        assert_eq!(form.edit(SettingsField::Username).marked, None);
        assert_eq!(form.edit(SettingsField::Username).cursor, 5);

        // 取消组合（空文本）会移除预编辑内容。
        assert!(form.replace_and_mark_utf16(SettingsField::Username, None, "hao", None));
        assert_eq!(form.username, "demo你hao");
        assert!(form.replace_and_mark_utf16(SettingsField::Username, None, "", None));
        assert_eq!(form.username, "demo你");
        assert_eq!(form.edit(SettingsField::Username).marked, None);
    }

    #[test]
    fn explicit_range_and_word_deletion() {
        let mut form = test_form();
        form.set_value(SettingsField::Username, "hello world");
        form.focus(SettingsField::Username);
        assert!(form.delete_backward(SettingsField::Username, true));
        assert_eq!(form.username, "hello ");
        assert!(form.delete_backward(SettingsField::Username, true));
        assert_eq!(form.username, "");

        form.set_value(SettingsField::Username, "hello world");
        form.focus(SettingsField::Username);
        assert!(form.move_home(SettingsField::Username, false));
        assert!(form.delete_forward(SettingsField::Username, true));
        assert_eq!(form.username, " world");

        let mut form = test_form();
        form.focus(SettingsField::Username);
        // 平台给出明确范围（UTF-16）时替换该范围而不是当前光标处。
        assert!(form.replace_text_utf16(SettingsField::Username, Some(1..3), "X"));
        assert_eq!(form.username, "dXo");
    }
}
