//! 设置页表单的纯数据状态（不依赖 GPUI，便于单测）。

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

pub(super) struct SettingsForm {
    pub server_url: String,
    pub username: String,
    /// 本次新输入的密码；留空表示沿用已保存的密码。
    pub password: String,
    /// 从 DPAPI 凭据文件解密出来的密码，仅保存在内存中。
    pub saved_password: Option<String>,
    pub focused: Option<SettingsField>,
}

impl SettingsForm {
    pub fn new(config: &NavidromeConfig, saved_password: Option<String>) -> Self {
        let saved_password = saved_password.filter(|password| !password.is_empty());
        Self {
            server_url: config.server_url.clone(),
            username: config.username.clone(),
            password: String::new(),
            saved_password,
            focused: None,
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

    /// 追加可打印文本（用于键盘输入与粘贴），自动过滤控制字符并限制长度。
    pub fn insert_text(&mut self, field: SettingsField, text: &str) {
        let limit = match field {
            SettingsField::ServerUrl => MAX_SERVER_URL_CHARS,
            SettingsField::Username => MAX_USERNAME_CHARS,
            SettingsField::Password => MAX_PASSWORD_CHARS,
        };
        let value = self.value_mut(field);
        let mut count = value.chars().count();
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            if count >= limit {
                break;
            }
            value.push(ch);
            count += 1;
        }
    }

    pub fn backspace(&mut self, field: SettingsField) {
        self.value_mut(field).pop();
    }

    /// 保存成功后把新密码转入“已保存”状态并清空输入框。
    pub fn mark_password_saved(&mut self) {
        if !self.password.is_empty() {
            self.saved_password = Some(std::mem::take(&mut self.password));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_masking_password_and_saved_fallback() {
        let config = NavidromeConfig {
            server_url: "http://nas:4533".into(),
            username: "demo".into(),
        };
        let mut form = SettingsForm::new(&config, Some("old-secret".into()));
        assert_eq!(form.server_url, "http://nas:4533");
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
        let config = NavidromeConfig::default();
        let mut form = SettingsForm::new(&config, None);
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
}
