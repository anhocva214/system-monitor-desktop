//! Lựa chọn của người dùng, lưu ở <app_config_dir>/settings.json.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// false = chế độ chỉ taskbar: không tạo cửa sổ widget (không chạy WebView2).
    pub show_widgets: bool,
    pub always_on_top: bool,
    pub tray_cpu: bool,
    pub tray_memory: bool,
    pub tray_network: bool,
    /// Thanh 3 thẻ số liệu gắn trên taskbar (chỉ Windows).
    pub taskbar_band: bool,
    /// 3 nút số liệu ở giữa taskbar (chỉ Windows). Không bật cùng lúc với thanh.
    pub taskbar_buttons: bool,
}

impl Default for Settings {
    fn default() -> Self {
        // Mặc định số liệu hiện ở thanh trên taskbar; icon số liệu ở khay tắt để không trùng.
        Self {
            show_widgets: true,
            always_on_top: false,
            tray_cpu: false,
            tray_memory: false,
            tray_network: false,
            taskbar_band: true,
            taskbar_buttons: false,
        }
    }
}

impl Settings {
    pub fn any_metric_tray(&self) -> bool {
        self.tray_cpu || self.tray_memory || self.tray_network
    }

    /// Thanh và nút taskbar loại trừ nhau. File của bản cũ có `taskbarButtons: true` mà chưa có
    /// `taskbarBand` → thanh (mặc định mới) thắng.
    fn normalized(mut self) -> Self {
        if self.taskbar_band {
            self.taskbar_buttons = false;
        }
        self
    }
}

fn path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("settings.json"))
}

/// File thiếu hoặc hỏng → dùng mặc định (không chặn app khởi động).
pub fn load(app: &AppHandle) -> Settings {
    path(app)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
        .unwrap_or_default()
        .normalized()
}

pub fn save(app: &AppHandle, s: &Settings) {
    let Some(p) = path(app) else { return };
    let result = p
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(&p, serde_json::to_vec_pretty(s).unwrap_or_default()));
    if let Err(e) = result {
        eprintln!("Không lưu được cài đặt vào {}: {e}", p.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"showWidgets":false}"#).unwrap();
        assert_eq!(s, Settings { show_widgets: false, ..Settings::default() });
    }

    #[test]
    fn band_replaces_buttons_from_old_settings_files() {
        let old: Settings = serde_json::from_str(r#"{"taskbarButtons":true}"#).unwrap();
        let s = old.normalized();
        assert!(s.taskbar_band && !s.taskbar_buttons);
        // Người dùng đã chọn nút (thanh tắt) thì giữ nguyên.
        let chose_buttons: Settings = serde_json::from_str(r#"{"taskbarBand":false,"taskbarButtons":true}"#).unwrap();
        assert_eq!(chose_buttons.normalized(), chose_buttons);
    }
}
