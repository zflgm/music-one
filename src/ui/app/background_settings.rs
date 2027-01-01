//! 设置页「背景与玻璃」：预设壁纸、自定义壁纸与参数滑杆。
//!
//! - 预设是预烘焙静态资源，点击即切换，不计算；
//! - 自定义壁纸只在「选择图片 / 松手调整模糊或饱和度」时在后台线程处理一次并写缓存，
//!   压暗只是运行时黑色遮罩，玻璃参数只改运行时主题变量，都不重算图片；
//! - 滑杆沿用窗口级鼠标捕获（见 `slider.rs`），鼠标移出轨道或窗口仍跟手，松手才保存。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, Div, FontWeight, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Stateful, canvas, div, prelude::*, px,
    relative, rgb,
};

use crate::core::{
    background as bg_worker,
    config::{BackgroundConfig, BackgroundSource},
    log,
};
use crate::ui::{background as bg_assets, theme};

use super::{MusicApp, NoticeKind, WorkerEvent};

pub(super) const BG_SLIDER_COUNT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BgSliderKind {
    Blur,
    Dim,
    Saturation,
    GlassTransparency,
    GlassHighlight,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct BgSliderDrag {
    pub kind: BgSliderKind,
    pub ratio: f32,
}

impl BgSliderKind {
    pub(super) fn index(self) -> usize {
        match self {
            BgSliderKind::Blur => 0,
            BgSliderKind::Dim => 1,
            BgSliderKind::Saturation => 2,
            BgSliderKind::GlassTransparency => 3,
            BgSliderKind::GlassHighlight => 4,
        }
    }

    fn id(self) -> &'static str {
        match self {
            BgSliderKind::Blur => "bg-slider-blur",
            BgSliderKind::Dim => "bg-slider-dim",
            BgSliderKind::Saturation => "bg-slider-saturation",
            BgSliderKind::GlassTransparency => "bg-slider-glass-transparency",
            BgSliderKind::GlassHighlight => "bg-slider-glass-highlight",
        }
    }

    fn group(self) -> &'static str {
        match self {
            BgSliderKind::Blur => "bg-group-blur",
            BgSliderKind::Dim => "bg-group-dim",
            BgSliderKind::Saturation => "bg-group-saturation",
            BgSliderKind::GlassTransparency => "bg-group-glass-transparency",
            BgSliderKind::GlassHighlight => "bg-group-glass-highlight",
        }
    }

    fn label(self) -> &'static str {
        match self {
            BgSliderKind::Blur => "壁纸模糊",
            BgSliderKind::Dim => "壁纸压暗",
            BgSliderKind::Saturation => "壁纸饱和度",
            BgSliderKind::GlassTransparency => "玻璃通透度",
            BgSliderKind::GlassHighlight => "玻璃边缘高光",
        }
    }

    fn range(self) -> (f32, f32) {
        match self {
            BgSliderKind::Blur => (0.0, 60.0),
            BgSliderKind::Dim => (0.0, 70.0),
            BgSliderKind::Saturation => (80.0, 140.0),
            BgSliderKind::GlassTransparency => (0.0, 100.0),
            BgSliderKind::GlassHighlight => (0.0, 100.0),
        }
    }

    fn config_value(self, bg: &BackgroundConfig) -> f32 {
        match self {
            BgSliderKind::Blur => bg.blur,
            BgSliderKind::Dim => bg.dim,
            BgSliderKind::Saturation => bg.saturation,
            BgSliderKind::GlassTransparency => bg.glass_transparency,
            BgSliderKind::GlassHighlight => bg.glass_highlight,
        }
    }

    fn set_config_value(self, bg: &mut BackgroundConfig, value: f32) {
        match self {
            BgSliderKind::Blur => bg.blur = value,
            BgSliderKind::Dim => bg.dim = value,
            BgSliderKind::Saturation => bg.saturation = value,
            BgSliderKind::GlassTransparency => bg.glass_transparency = value,
            BgSliderKind::GlassHighlight => bg.glass_highlight = value,
        }
    }

    fn ratio_of(self, bg: &BackgroundConfig) -> f32 {
        let (min, max) = self.range();
        ((self.config_value(bg) - min) / (max - min)).clamp(0.0, 1.0)
    }

    fn value_from_ratio(self, ratio: f32) -> f32 {
        let (min, max) = self.range();
        let value = min + ratio.clamp(0.0, 1.0) * (max - min);
        value.round().clamp(min, max)
    }

    fn format_value(self, value: f32) -> String {
        match self {
            BgSliderKind::Blur => format!("{value:.0} px"),
            _ => format!("{value:.0}%"),
        }
    }

    fn affects_wallpaper_cache(self) -> bool {
        matches!(self, BgSliderKind::Blur | BgSliderKind::Saturation)
    }
}

impl MusicApp {
    // ---------- 背景状态与后台任务 ----------

    /// 启动时恢复背景：默认预设直接用嵌入图（深/浅各一张）；壁纸优先读匹配指纹的缓存，缺失才后台处理一次。
    pub(super) fn init_background(&mut self, cx: &mut Context<Self>) {
        theme::set_glass_tuning(
            self.config.background.glass_transparency,
            self.config.background.glass_highlight,
        );
        self.background_error = None;
        self.background_processing = false;
        self.background_job_key = None;
        match self.config.background.source {
            BackgroundSource::Preset => {
                // 默认背景由 theme::ambient_light 直接铺在根节点上，不再解码静态图片。
                self.background_image = None;
            }
            BackgroundSource::Wallpaper => {
                if let Some(cached) = bg_worker::cached_wallpaper_for(&self.config.background) {
                    if let Some(image) = bg_assets::load_wallpaper_image(&cached) {
                        log::info(format!("读取壁纸缓存：{}", cached.display()));
                        self.background_image = Some(image);
                        return;
                    }
                }
                // 缓存不存在：先显示默认背景作为占位，后台线程处理一次壁纸并写缓存。
                self.background_image = None;
                self.request_wallpaper_processing(cx);
            }
        }
    }

    /// 深浅主题切换时刷新背景：默认环境光由 theme 按主题自动切换；自定义壁纸保持不变。
    pub(super) fn reload_background_for_theme(&mut self, _light: bool) {
        if self.config.background.source == BackgroundSource::Preset {
            self.background_image = None;
        }
    }

    fn save_background_config(&mut self, cx: &mut Context<Self>) {
        self.config.background = self.config.background.clone().normalized();
        if let Err(error) = self.config.save_to(&crate::core::config::config_path()) {
            log::warn(format!("保存背景配置失败：{error:#}"));
        }
        cx.notify();
    }

    pub(super) fn click_pick_wallpaper(&mut self, cx: &mut Context<Self>) {
        if self.background_picker_open {
            return;
        }
        // 不能在 UI 回调里同步调用阻塞式原生对话框：对话框的模态消息循环会重入 GPUI
        // 并尝试再次借用 App，触发 RefCell panic。放到后台线程，结果通过 WorkerEvent 回传。
        self.background_picker_open = true;
        cx.notify();
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let picked = choose_wallpaper_image_file();
            let _ = tx.send(WorkerEvent::WallpaperPicked(picked));
        });
    }

    pub(super) fn handle_wallpaper_picked(
        &mut self,
        picked: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.background_picker_open = false;
        let Some(path) = picked else {
            cx.notify();
            return;
        };
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp") {
            self.show_toast(
                NoticeKind::Error,
                "仅支持 JPG / PNG / WebP / BMP 图片",
                cx,
            );
            return;
        }
        self.config.background.wallpaper_path = Some(path.to_string_lossy().into_owned());
        self.config.background.source = BackgroundSource::Wallpaper;
        self.background_error = None;
        log::info(format!("选择自定义壁纸：{}", path.display()));
        self.save_background_config(cx);
        self.request_wallpaper_processing(cx);
    }

    pub(super) fn clear_background_wallpaper(&mut self, cx: &mut Context<Self>) {
        self.config.background.wallpaper_path = None;
        self.config.background.source = BackgroundSource::Preset;
        self.background_processing = false;
        self.background_job_key = None;
        self.background_error = None;
        self.background_image = None;
        log::info("已清除自定义壁纸，恢复使用默认背景预设");
        self.save_background_config(cx);
        self.show_toast(NoticeKind::Info, "已清除壁纸，恢复使用默认背景", cx);
    }

    pub(super) fn reset_background_defaults(&mut self, cx: &mut Context<Self>) {
        self.config.background = BackgroundConfig::default();
        theme::set_glass_tuning(
            self.config.background.glass_transparency,
            self.config.background.glass_highlight,
        );
        self.background_processing = false;
        self.background_job_key = None;
        self.background_error = None;
        self.background_image = None;
        log::info("背景与玻璃参数已恢复默认");
        self.save_background_config(cx);
        self.show_toast(NoticeKind::Info, "背景与玻璃参数已恢复默认", cx);
    }

    /// 需要时为自定义壁纸生成一次缓存（后台线程），完成后通过 `WorkerEvent::BackgroundReady` 回传。
    pub(super) fn request_wallpaper_processing(&mut self, cx: &mut Context<Self>) {
        if self.config.background.source != BackgroundSource::Wallpaper {
            self.background_processing = false;
            self.background_job_key = None;
            return;
        }
        let Some(raw_path) = self.config.background.wallpaper_path.clone() else {
            self.background_processing = false;
            self.background_error = Some("尚未选择壁纸文件".to_string());
            cx.notify();
            return;
        };
        let path = PathBuf::from(raw_path);
        if !path.is_file() {
            let message = "找不到壁纸文件，请重新选择".to_string();
            log::warn(format!("壁纸文件不存在：{}", path.display()));
            self.background_processing = false;
            self.background_job_key = None;
            self.background_error = Some(message.clone());
            self.show_toast(NoticeKind::Error, message, cx);
            return;
        }
        let blur = self.config.background.blur;
        let saturation = self.config.background.saturation;
        if let Some(cached) = bg_worker::cached_wallpaper_for(&self.config.background) {
            if let Some(image) = bg_assets::load_wallpaper_image(&cached) {
                self.background_image = Some(image);
                self.background_processing = false;
                self.background_job_key = None;
                self.background_error = None;
                cx.notify();
                return;
            }
        }
        let Some(key) = bg_worker::fingerprint(&path, blur, saturation) else {
            self.background_processing = false;
            self.background_job_key = None;
            self.background_error = Some("无法读取壁纸文件".to_string());
            cx.notify();
            return;
        };
        if self.background_job_key.as_deref() == Some(key.as_str()) && self.background_processing {
            return;
        }
        self.background_processing = true;
        self.background_error = None;
        self.background_job_key = Some(key.clone());
        let tx = self.worker_tx.clone();
        log::info(format!(
            "开始处理壁纸：模糊 {:.0}px · 饱和度 {:.0}%",
            blur, saturation
        ));
        std::thread::spawn(move || {
            let result = bg_worker::build_wallpaper_cache(&path, blur, saturation);
            let _ = tx.send(WorkerEvent::BackgroundReady { key, result });
        });
        cx.notify();
    }

    pub(super) fn handle_background_ready(
        &mut self,
        key: String,
        result: Result<PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        if self.background_job_key.as_deref() != Some(key.as_str()) {
            // 期间用户又改了参数或切走预设：旧任务结果直接丢弃。
            return;
        }
        self.background_job_key = None;
        self.background_processing = false;
        let still_current = self.config.background.source == BackgroundSource::Wallpaper
            && self.config.background.wallpaper_path.as_deref().is_some_and(|raw| {
                bg_worker::fingerprint(
                    Path::new(raw),
                    self.config.background.blur,
                    self.config.background.saturation,
                )
                .as_deref()
                    == Some(key.as_str())
            });
        if !still_current {
            cx.notify();
            return;
        }
        match result {
            Ok(cached) => match bg_assets::load_wallpaper_image(&cached) {
                Some(image) => {
                    log::info(format!("壁纸处理完成并已加载：{}", cached.display()));
                    self.background_image = Some(image);
                    self.background_error = None;
                }
                None => {
                    let message = "壁纸缓存读取失败".to_string();
                    log::warn(message.clone());
                    self.background_error = Some(message.clone());
                    self.show_toast(NoticeKind::Error, message, cx);
                }
            },
            Err(error) => {
                log::warn(format!("壁纸处理失败：{error}"));
                self.background_error = Some(error.clone());
                self.show_toast(NoticeKind::Error, format!("壁纸处理失败：{error}"), cx);
            }
        }
        cx.notify();
    }

    // ---------- 设置页滑杆交互 ----------

    fn bg_slider_bounds(&self, kind: BgSliderKind) -> Option<Bounds<Pixels>> {
        self.bg_slider_bounds[kind.index()].borrow().clone()
    }

    fn bg_display_ratio(&self, kind: BgSliderKind) -> f32 {
        if let Some(drag) = self.bg_slider_drag.filter(|drag| drag.kind == kind) {
            return drag.ratio.clamp(0.0, 1.0);
        }
        kind.ratio_of(&self.config.background)
    }

    pub(super) fn begin_bg_slider_drag(
        &mut self,
        kind: BgSliderKind,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.bg_slider_bounds(kind) else {
            return;
        };
        let Some(ratio) = ratio_from_x(&bounds, event.position.x) else {
            return;
        };
        self.bg_slider_drag = Some(BgSliderDrag { kind, ratio });
        self.apply_bg_slider_ratio(kind, ratio, cx);
    }

    pub(super) fn handle_bg_slider_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.bg_slider_drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_bg_slider_drag(cx);
            return;
        }
        let Some(bounds) = self.bg_slider_bounds(drag.kind) else {
            return;
        };
        if let Some(ratio) = ratio_from_x(&bounds, event.position.x) {
            self.apply_bg_slider_ratio(drag.kind, ratio, cx);
        }
    }

    pub(super) fn handle_bg_slider_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.bg_slider_drag {
            if let Some(ratio) = self
                .bg_slider_bounds(drag.kind)
                .and_then(|bounds| ratio_from_x(&bounds, event.position.x))
            {
                self.apply_bg_slider_ratio(drag.kind, ratio, cx);
            }
        }
        self.finish_bg_slider_drag(cx);
    }

    fn apply_bg_slider_ratio(
        &mut self,
        kind: BgSliderKind,
        ratio: f32,
        cx: &mut Context<Self>,
    ) {
        let ratio = ratio.clamp(0.0, 1.0);
        let Some(drag) = self.bg_slider_drag.as_mut() else {
            return;
        };
        if drag.kind != kind {
            return;
        }
        drag.ratio = ratio;
        let value = kind.value_from_ratio(ratio);
        kind.set_config_value(&mut self.config.background, value);
        if matches!(
            kind,
            BgSliderKind::GlassTransparency | BgSliderKind::GlassHighlight
        ) {
            theme::set_glass_tuning(
                self.config.background.glass_transparency,
                self.config.background.glass_highlight,
            );
        }
        cx.notify();
    }

    pub(super) fn finish_bg_slider_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.bg_slider_drag.take() else {
            return;
        };
        theme::set_glass_tuning(
            self.config.background.glass_transparency,
            self.config.background.glass_highlight,
        );
        self.save_background_config(cx);
        let value = drag.kind.config_value(&self.config.background);
        log::info(format!(
            "背景参数更新：{} = {}",
            drag.kind.label(),
            drag.kind.format_value(value)
        ));
        if drag.kind.affects_wallpaper_cache()
            && self.config.background.source == BackgroundSource::Wallpaper
        {
            self.request_wallpaper_processing(cx);
        }
    }

    // ---------- 设置页渲染 ----------

    pub(super) fn render_background_wallpaper_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let bg = &self.config.background;
        let mut status_lines: Vec<String> = Vec::new();
        let using_wallpaper = bg.source == BackgroundSource::Wallpaper;
        if using_wallpaper {
            let file_label = bg
                .wallpaper_path
                .as_deref()
                .and_then(|path| Path::new(path).file_name().and_then(|name| name.to_str()))
                .unwrap_or("未选择文件")
                .to_string();
            if self.background_processing {
                status_lines.push(format!("正在处理壁纸「{file_label}」…（只处理这一次，之后直接读缓存）"));
            } else if let Some(error) = &self.background_error {
                status_lines.push(format!("处理失败：{error}"));
            } else {
                status_lines.push(format!("当前壁纸：{file_label}"));
                if bg_worker::cached_wallpaper_for(bg).is_some() {
                    status_lines.push("已写入本地缓存，下次启动直接读取，不再计算".to_string());
                }
            }
        } else {
            status_lines.push("当前使用默认背景（随深/浅主题切换的环境光，启动只栅格化一次，不计算）".to_string());
        }
        let mut text_col = div().flex().flex_col().gap(px(3.)).min_w(px(0.));
        for (index, line) in status_lines.into_iter().enumerate() {
            text_col = text_col.child(
                div()
                    .text_size(px(if index == 0 { 12.5 } else { 11.5 }))
                    .text_color(if using_wallpaper && self.background_error.is_some() {
                        rgb(0xFF8A8A)
                    } else if index == 0 {
                        rgb(theme::TEXT_SECONDARY())
                    } else {
                        rgb(theme::TEXT_MUTED())
                    })
                    .child(line),
            );
        }

        let mut buttons = div().flex().items_center().gap(px(8.));
        buttons = buttons.child(
            pill_button(
                "bg-pick-wallpaper",
                if self.background_picker_open {
                    "选择中…"
                } else {
                    "选择图片…"
                },
                !self.background_picker_open,
            )
            .on_click(cx.listener(|this, _event, _window, cx| this.click_pick_wallpaper(cx))),
        );
        if using_wallpaper {
            buttons = buttons.child(
                pill_button("bg-clear-wallpaper", "清除壁纸", false).on_click(
                    cx.listener(|this, _event, _window, cx| this.clear_background_wallpaper(cx)),
                ),
            );
        }
        buttons = buttons.child(
            pill_button("bg-reset-defaults", "恢复默认", false).on_click(
                cx.listener(|this, _event, _window, cx| this.reset_background_defaults(cx)),
            ),
        );

        let right = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .min_w(px(0.))
            .child(text_col)
            .child(buttons);
        setting_custom_row("背景壁纸", right.into_any_element())
    }

    pub(super) fn render_background_slider_row(
        &self,
        kind: BgSliderKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = kind.config_value(&self.config.background);
        let ratio = self.bg_display_ratio(kind);
        let dragging = self
            .bg_slider_drag
            .is_some_and(|drag| drag.kind == kind);
        let bounds = self.bg_slider_bounds_rc(kind);
        let surface = bg_slider_surface(kind, ratio, dragging, bounds, cx);
        div()
            .flex()
            .items_center()
            .gap(px(24.))
            .py(px(5.))
            .child(
                div()
                    .w(px(120.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(kind.label()),
            )
            .child(surface.w(px(360.)).flex_none())
            .child(
                div()
                    .w(px(64.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_SECONDARY()))
                    .child(kind.format_value(value)),
            )
            .into_any_element()
    }

    pub(super) fn render_background_hint(&self) -> AnyElement {
        div()
            .pt(px(2.))
            .text_size(px(11.5))
            .line_height(px(18.))
            .text_color(rgb(theme::TEXT_MUTED()))
            .child("壁纸模糊、饱和度只在选择或松手调整时处理一次并缓存；压暗为实时黑色遮罩；玻璃通透度与高光只改运行时主题参数。壁纸的对比度适配后续再专门打磨；默认使用随主题切换的环境光背景与真实透镜玻璃。")
            .into_any_element()
    }

    fn bg_slider_bounds_rc(&self, kind: BgSliderKind) -> Rc<RefCell<Option<Bounds<Pixels>>>> {
        self.bg_slider_bounds[kind.index()].clone()
    }
}

fn ratio_from_x(bounds: &Bounds<Pixels>, x: Pixels) -> Option<f32> {
    let width = bounds.size.width.as_f32();
    if width <= 0.0 {
        return None;
    }
    let relative_x = (x - bounds.origin.x).as_f32();
    Some((relative_x / width).clamp(0.0, 1.0))
}

fn setting_custom_row(label: &'static str, right: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(24.))
        .py(px(5.))
        .child(
            div()
                .w(px(120.))
                .flex_none()
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_MUTED()))
                .child(label),
        )
        .child(div().flex_1().min_w(px(0.)).child(right))
        .into_any_element()
}

fn pill_button(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.))
        .px(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(if primary {
            theme::accent_border()
        } else {
            theme::glass_border()
        })
        .bg(if primary {
            theme::accent_soft_background()
        } else {
            theme::subtle_surface()
        })
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .hover(|style| style.bg(theme::hover_bg()))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if primary {
            theme::accent_text_hsla()
        } else {
            theme::text_secondary_hsla()
        })
        .child(label)
}

fn bg_slider_surface(
    kind: BgSliderKind,
    ratio: f32,
    dragging: bool,
    bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    cx: &mut Context<MusicApp>,
) -> Stateful<Div> {
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bounds_canvas = canvas(
        |_, _, _| {},
        move |new_bounds, _, _, _| {
            *bounds.borrow_mut() = Some(new_bounds);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    div()
        .id(kind.id())
        .group(kind.group())
        .relative()
        .h(px(20.))
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                this.begin_bg_slider_drag(kind, event, cx);
            }),
        )
        .child(
            div()
                .relative()
                .w_full()
                .h(px(4.))
                .group_hover(kind.group(), |style| style.h(px(6.)))
                .rounded_full()
                .bg(rgb(theme::PROGRESS_TRACK()))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(ratio))
                        .rounded_full()
                        .bg(rgb(theme::ACCENT())),
                ),
        )
        .child(bounds_canvas)
        .child(
            div()
                .absolute()
                .top(px(5.))
                .left(relative(ratio))
                .ml(px(-5.))
                .size(px(10.))
                .rounded_full()
                .bg(rgb(theme::ACCENT()))
                .border_2()
                .border_color(rgb(theme::BG()))
                .opacity(if dragging { 1.0 } else { 0.0 })
                .group_hover(kind.group(), |style| style.opacity(1.0)),
        )
}

#[cfg(windows)]
fn choose_wallpaper_image_file() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let mut buffer = vec![0u16; 32768];
    let filter: Vec<u16> = "图片文件 (*.jpg;*.jpeg;*.png;*.webp;*.bmp)\0*.jpg;*.jpeg;*.png;*.webp;*.bmp\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "选择背景壁纸\0".encode_utf16().collect();
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = GetForegroundWindow();
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buffer.as_mut_ptr();
        ofn.nMaxFile = buffer.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_NOCHANGEDIR;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
        let length = buffer.iter().position(|&ch| ch == 0).unwrap_or(0);
        if length == 0 {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(&buffer[..length])))
    }
}

#[cfg(not(windows))]
fn choose_wallpaper_image_file() -> Option<PathBuf> {
    None
}
