//! 顶部搜索框的纯数据编辑状态（不依赖 GPUI，便于单测）。
//!
//! 与设置页输入框共用字符索引与 UTF-16 转换约定；支持中文输入法预编辑、选区、
//! 快捷键编辑（复制/剪切/粘贴/全选/退格/删除/方向键/Home/End）。

use std::ops::Range;

use super::settings_form::{
    FieldEditState, char_count, char_to_utf16, utf16_to_char,
};

const MAX_QUERY_CHARS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchBox {
    pub query: String,
    pub edit: FieldEditState,
}

impl SearchBox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn char_len(&self) -> usize {
        char_count(&self.query)
    }

    pub fn trimmed(&self) -> &str {
        self.query.trim()
    }

    pub fn is_active(&self) -> bool {
        !self.trimmed().is_empty()
    }

    pub fn focus(&mut self) {
        let len = self.char_len();
        self.edit = FieldEditState {
            cursor: len,
            anchor: len,
            marked: None,
        };
    }

    pub fn blur(&mut self) {
        self.edit.marked = None;
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        let len = self.char_len();
        self.edit.cursor = len;
        self.edit.anchor = len;
        self.edit.marked = None;
    }

    pub fn clear(&mut self) {
        self.set_query(String::new());
    }

    fn char_to_byte(&self, char_index: usize) -> usize {
        self.query
            .char_indices()
            .nth(char_index)
            .map(|(byte, _)| byte)
            .unwrap_or(self.query.len())
    }

    fn slice_chars(&self, range: Range<usize>) -> String {
        let total = self.char_len();
        let start = range.start.min(total);
        let end = range.end.max(start).min(total);
        self.query.chars().skip(start).take(end - start).collect()
    }

    fn replace_chars(&mut self, range: Range<usize>, replacement: &str) -> bool {
        let total = self.char_len();
        let start = range.start.min(total);
        let end = range.end.max(start).min(total);
        let replacement_chars: Vec<char> = replacement.chars().collect();
        let available = MAX_QUERY_CHARS.saturating_sub(total - (end - start));
        let take = replacement_chars.len().min(available);
        let insertion: String = replacement_chars.into_iter().take(take).collect();
        let byte_start = self.char_to_byte(start);
        let byte_end = self.char_to_byte(end);
        self.query.replace_range(byte_start..byte_end, &insertion);
        let new_cursor = start + char_count(&insertion);
        self.edit.cursor = new_cursor;
        self.edit.anchor = new_cursor;
        self.edit.marked = None;
        true
    }

    fn range_to_replace(&self) -> Range<usize> {
        if let Some(marked) = &self.edit.marked {
            marked.clone()
        } else if let Some(selection) = self.edit.selection() {
            selection
        } else {
            self.edit.cursor..self.edit.cursor
        }
    }

    // ---------- 与 GPUI 的 UTF-16 接口 ----------

    pub fn text_for_utf16_range(&self, range: Range<usize>) -> (String, Range<usize>) {
        let start = utf16_to_char(&self.query, range.start);
        let end = utf16_to_char(&self.query, range.end);
        let adjusted = char_to_utf16(&self.query, start)..char_to_utf16(&self.query, end);
        (
            self.slice_chars(start.min(end)..start.max(end)),
            adjusted,
        )
    }

    pub fn selection_utf16(&self) -> (Range<usize>, bool) {
        let cursor = self.edit.cursor.min(self.char_len());
        let anchor = self.edit.anchor.min(self.char_len());
        let reversed = cursor < anchor;
        let start = cursor.min(anchor);
        let end = cursor.max(anchor);
        (
            char_to_utf16(&self.query, start)..char_to_utf16(&self.query, end),
            reversed,
        )
    }

    pub fn marked_range_utf16(&self) -> Option<Range<usize>> {
        let marked = self.edit.marked.clone()?;
        let start = marked.start.min(self.char_len());
        let end = marked.end.min(self.char_len()).max(start);
        Some(char_to_utf16(&self.query, start)..char_to_utf16(&self.query, end))
    }

    pub fn replace_utf16_range(&mut self, range: Option<Range<usize>>, text: &str) -> bool {
        let char_range = match range {
            Some(range) => {
                let start = utf16_to_char(&self.query, range.start);
                let end = utf16_to_char(&self.query, range.end);
                start.min(end)..start.max(end)
            }
            None => self.range_to_replace(),
        };
        self.replace_chars(char_range, text)
    }

    pub fn replace_and_mark_utf16(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
    ) -> bool {
        let char_range = match range {
            Some(range) => {
                let start = utf16_to_char(&self.query, range.start);
                let end = utf16_to_char(&self.query, range.end);
                start.min(end)..start.max(end)
            }
            None => self.range_to_replace(),
        };
        let total = self.char_len();
        let start = char_range.start.min(total);
        let end = char_range.end.max(start).min(total);
        let replacement_chars: Vec<char> = new_text.chars().collect();
        let available = MAX_QUERY_CHARS.saturating_sub(total - (end - start));
        let take = replacement_chars.len().min(available);
        let insertion: String = replacement_chars.iter().take(take).collect();
        let byte_start = self.char_to_byte(start);
        let byte_end = self.char_to_byte(end);
        self.query.replace_range(byte_start..byte_end, &insertion);
        let inserted_len = char_count(&insertion);
        if inserted_len == 0 {
            self.edit.marked = None;
            self.edit.cursor = start;
            self.edit.anchor = start;
        } else {
            self.edit.marked = Some(start..start + inserted_len);
            let selected = new_selected_range.unwrap_or(inserted_len..inserted_len);
            let selected_start = start
                + utf16_to_char(&insertion, selected.start).min(inserted_len);
            let selected_end = start + utf16_to_char(&insertion, selected.end).min(inserted_len);
            self.edit.cursor = selected_end;
            self.edit.anchor = selected_start;
        }
        true
    }

    pub fn unmark(&mut self) {
        self.edit.marked = None;
    }

    // ---------- 键盘编辑操作 ----------

    pub fn set_cursor_from_click(&mut self, char_index: usize, extend_selection: bool) {
        let cursor = char_index.min(self.char_len());
        self.edit.cursor = cursor;
        if !extend_selection {
            self.edit.anchor = cursor;
        }
        self.edit.marked = None;
    }

    pub fn select_all(&mut self) {
        self.edit.anchor = 0;
        self.edit.cursor = self.char_len();
        self.edit.marked = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        self.edit.selection().map(|range| self.slice_chars(range))
    }

    pub fn cut_selection(&mut self) -> Option<String> {
        let text = self.selected_text()?;
        if text.is_empty() {
            return None;
        }
        let range = self.edit.selection()?;
        self.replace_chars(range, "");
        Some(text)
    }

    pub fn paste_text(&mut self, text: &str) -> bool {
        let single_line: String = text.chars().filter(|ch| *ch != '\r' && *ch != '\n').collect();
        if single_line.is_empty() {
            return false;
        }
        self.replace_chars(self.range_to_replace(), &single_line)
    }

    pub fn delete_backward(&mut self) -> bool {
        if let Some(selection) = self.edit.selection() {
            return self.replace_chars(selection, "");
        }
        if self.edit.cursor == 0 {
            return false;
        }
        let start = self.edit.cursor - 1;
        self.replace_chars(start..self.edit.cursor, "")
    }

    pub fn delete_forward(&mut self) -> bool {
        if let Some(selection) = self.edit.selection() {
            return self.replace_chars(selection, "");
        }
        if self.edit.cursor >= self.char_len() {
            return false;
        }
        let end = self.edit.cursor + 1;
        self.replace_chars(self.edit.cursor..end, "")
    }

    fn set_cursor(&mut self, cursor: usize, extend_selection: bool) {
        let cursor = cursor.min(self.char_len());
        self.edit.cursor = cursor;
        if !extend_selection {
            self.edit.anchor = cursor;
        }
        self.edit.marked = None;
    }

    pub fn move_left(&mut self, extend_selection: bool, by_word: bool) -> bool {
        let previous = (self.edit.cursor, self.edit.anchor);
        let mut cursor = self.edit.cursor;
        if !extend_selection {
            if let Some(selection) = self.edit.selection() {
                cursor = selection.start;
                self.set_cursor(cursor, false);
                return (self.edit.cursor, self.edit.anchor) != previous;
            }
        }
        if by_word {
            let chars: Vec<char> = self.query.chars().collect();
            let mut index = cursor.min(chars.len());
            while index > 0 && chars[index - 1].is_whitespace() {
                index -= 1;
            }
            while index > 0 && !chars[index - 1].is_whitespace() {
                index -= 1;
            }
            cursor = index;
        } else if cursor > 0 {
            cursor -= 1;
        }
        self.set_cursor(cursor, extend_selection);
        (self.edit.cursor, self.edit.anchor) != previous
    }

    pub fn move_right(&mut self, extend_selection: bool, by_word: bool) -> bool {
        let previous = (self.edit.cursor, self.edit.anchor);
        let len = self.char_len();
        let mut cursor = self.edit.cursor;
        if !extend_selection {
            if let Some(selection) = self.edit.selection() {
                cursor = selection.end;
                self.set_cursor(cursor, false);
                return (self.edit.cursor, self.edit.anchor) != previous;
            }
        }
        if by_word {
            let chars: Vec<char> = self.query.chars().collect();
            let mut index = cursor.min(chars.len());
            while index < chars.len() && chars[index].is_whitespace() {
                index += 1;
            }
            while index < chars.len() && !chars[index].is_whitespace() {
                index += 1;
            }
            cursor = index;
        } else if cursor < len {
            cursor += 1;
        }
        self.set_cursor(cursor, extend_selection);
        (self.edit.cursor, self.edit.anchor) != previous
    }

    pub fn move_home(&mut self, extend_selection: bool) -> bool {
        let previous = (self.edit.cursor, self.edit.anchor);
        self.set_cursor(0, extend_selection);
        (self.edit.cursor, self.edit.anchor) != previous
    }

    pub fn move_end(&mut self, extend_selection: bool) -> bool {
        let previous = (self.edit.cursor, self.edit.anchor);
        let len = self.char_len();
        self.set_cursor(len, extend_selection);
        (self.edit.cursor, self.edit.anchor) != previous
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_backspace_editing() {
        let mut search = SearchBox::new();
        search.focus();
        search.replace_utf16_range(Some(0..0), "周杰伦");
        assert_eq!(search.query, "周杰伦");
        assert_eq!(search.edit.cursor, 3);
        assert!(search.delete_backward());
        assert_eq!(search.query, "周杰");
        assert!(search.delete_forward() == false);
        search.move_home(false);
        assert!(search.delete_forward());
        assert_eq!(search.query, "杰");
    }

    #[test]
    fn select_all_copy_cut_paste_and_clear() {
        let mut search = SearchBox::new();
        search.focus();
        search.replace_utf16_range(Some(0..0), "abc 晴天");
        search.select_all();
        assert_eq!(search.selected_text().as_deref(), Some("abc 晴天"));
        let copied = search.selected_text().unwrap();
        assert_eq!(search.cut_selection().as_deref(), Some("abc 晴天"));
        assert!(search.query.is_empty());
        assert!(search.paste_text(&copied));
        assert_eq!(search.query, "abc 晴天");
        assert!(!search.paste_text("\n\r"));
    }

    #[test]
    fn utf16_range_roundtrip_with_emoji() {
        let mut search = SearchBox::new();
        search.set_query("a😀b");
        // 😀 占 2 个 UTF-16 单元：a(1) 😀(2) b(1)
        let (text, adjusted) = search.text_for_utf16_range(1..3);
        assert_eq!(text, "😀");
        assert_eq!(adjusted, 1..3);
        assert!(search.replace_utf16_range(Some(1..3), "星"));
        assert_eq!(search.query, "a星b");
    }

    #[test]
    fn ime_marked_text_edits_and_replaces_selection() {
        let mut search = SearchBox::new();
        search.focus();
        search.replace_and_mark_utf16(Some(0..0), "zhou", Some(4..4));
        assert_eq!(search.query, "zhou");
        assert_eq!(search.edit.marked, Some(0..4));
        search.replace_and_mark_utf16(Some(0..4), "周杰伦", Some(3..3));
        assert_eq!(search.query, "周杰伦");
        assert_eq!(search.edit.marked, Some(0..3));
        search.unmark();
        assert_eq!(search.edit.marked, None);
        search.replace_utf16_range(Some(3..3), "！");
        assert_eq!(search.query, "周杰伦！");
    }

    #[test]
    fn selection_navigation_and_word_move() {
        let mut search = SearchBox::new();
        search.set_query("hello world");
        for _ in 0..5 {
            search.move_left(false, false);
        }
        assert_eq!(search.edit.cursor, 6);
        assert!(search.move_left(false, true));
        assert_eq!(search.edit.cursor, 0);
        assert!(search.move_right(false, true));
        assert_eq!(search.edit.cursor, 5);
        search.move_right(true, false);
        assert_eq!(search.edit.selection(), Some(5..6));
        search.move_left(false, false);
        assert_eq!(search.edit.cursor, 5);
        assert_eq!(search.edit.selection(), None);
    }
}
