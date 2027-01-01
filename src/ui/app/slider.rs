//! 自定义轻量滑块（进度条 / 音量条）与全局拖动收尾逻辑。
//!
//! 设计要点：
//! - 拖动时 UI 使用本地 `slider_drag.ratio`，不被 120ms ticker 回传的旧引擎进度拽回；
//! - 按下后由窗口级鼠标监听（canvas paint 中注册 `window.on_mouse_event`）接管，
//!   鼠标移出细轨道乃至移出应用窗口仍连续跟手，窗口外松手也能正常收尾；
//! - 进度条拖动中只更新显示，松手才 `seek_to + save_queue`；音量条拖动中只做节流引擎预览，松手才写配置和日志。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Stateful, canvas, div, prelude::*, px, relative, rgb,
};

use crate::core::log;
use crate::player::PlayerState;
use crate::ui::theme;

use super::MusicApp;

const SLIDER_HEIGHT: f32 = 20.0;
const VOLUME_PREVIEW_INTERVAL: Duration = Duration::from_millis(16);
const PROGRESS_HOLD_WINDOW: Duration = Duration::from_millis(450);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SliderKind {
    Progress,
    MiniProgress,
    Volume,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SliderDragState {
    pub kind: SliderKind,
    pub ratio: f32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ProgressHold {
    pub ratio: f32,
    pub position_secs: f64,
    pub until: Instant,
}

impl SliderKind {
    fn is_progress(self) -> bool {
        matches!(self, SliderKind::Progress | SliderKind::MiniProgress)
    }

    fn bounds(self, app: &MusicApp) -> Option<Bounds<Pixels>> {
        match self {
            SliderKind::Progress => app.progress_bounds.borrow().clone(),
            SliderKind::MiniProgress => app.mini_progress_bounds.borrow().clone(),
            SliderKind::Volume => app.volume_bounds.borrow().clone(),
        }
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

/// 拖动预览与松手落值共用同一套四舍五入规则，避免松手前后显示值差 1%。
fn volume_percent_from_ratio(ratio: f32) -> f64 {
    ((ratio.clamp(0.0, 1.0) as f64) * 100.0).round()
}

/// 供播放条 / 迷你播放条共用：返回当前应显示的 (进度比例, 当前秒数, 总时长)。
impl MusicApp {
    pub(super) fn displayed_progress(&self, state: &PlayerState) -> (f32, f64, f64) {
        let duration = state.duration_secs.max(0.0);
        if let Some(drag) = self.slider_drag.filter(|drag| drag.kind.is_progress()) {
            let ratio = drag.ratio.clamp(0.0, 1.0);
            let position = if duration > 0.0 {
                (ratio as f64 * duration).clamp(0.0, duration)
            } else {
                0.0
            };
            return (ratio, position, duration);
        }
        if let Some(hold) = self.progress_hold {
            if Instant::now() < hold.until {
                let ratio = if duration > 0.0 {
                    (hold.position_secs / duration).clamp(0.0, 1.0) as f32
                } else {
                    hold.ratio.clamp(0.0, 1.0)
                };
                return (ratio, hold.position_secs.clamp(0.0, duration.max(0.0)), duration);
            }
        }
        music_one_progress_from_state(state)
    }

    pub(super) fn displayed_volume_percent(&self, state: &PlayerState) -> f32 {
        if let Some(drag) = self.slider_drag.filter(|drag| drag.kind == SliderKind::Volume) {
            return (drag.ratio.clamp(0.0, 1.0) * 100.0).round();
        }
        state.volume.clamp(0.0, 100.0) as f32
    }

    pub(super) fn begin_slider_drag(
        &mut self,
        kind: SliderKind,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = kind.bounds(self) else {
            return;
        };
        let Some(ratio) = ratio_from_x(&bounds, event.position.x) else {
            return;
        };
        if kind.is_progress() && self.engine.state().duration_secs <= 0.0 {
            return;
        }
        self.progress_hold = None;
        if kind == SliderKind::Volume {
            self.muted_volume = None;
            self.volume_preview_last_at = None;
            self.preview_volume(volume_percent_from_ratio(ratio), true);
        }
        self.slider_drag = Some(SliderDragState { kind, ratio });
        cx.notify();
    }

    pub(super) fn handle_root_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if self.slider_drag.is_some() {
            self.handle_slider_mouse_move(event, cx);
            return;
        }
        if self.bg_slider_drag.is_some() {
            self.handle_bg_slider_mouse_move(event, cx);
            return;
        }
        self.handle_playlist_drag_mouse_move(event, cx);
    }

    pub(super) fn handle_root_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        cx: &mut Context<Self>,
    ) {
        if self.slider_drag.is_some() {
            if let Some(drag) = self.slider_drag {
                if let Some(ratio) = drag
                    .kind
                    .bounds(self)
                    .and_then(|bounds| ratio_from_x(&bounds, event.position.x))
                {
                    self.update_slider_ratio(drag.kind, ratio, cx, false);
                }
            }
            self.finish_slider_drag(cx);
            return;
        }
        if self.bg_slider_drag.is_some() {
            self.handle_bg_slider_mouse_up(event, cx);
            return;
        }
        self.finish_playlist_drag(cx);
    }

    fn handle_slider_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.slider_drag else {
            return;
        };
        // 松开事件可能在窗口外丢失；重新进入窗口移动但已无左键按下时按松手收尾。
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_slider_drag(cx);
            return;
        }
        if let Some(ratio) = drag
            .kind
            .bounds(self)
            .and_then(|bounds| ratio_from_x(&bounds, event.position.x))
        {
            self.update_slider_ratio(drag.kind, ratio, cx, false);
        }
    }

    fn update_slider_ratio(
        &mut self,
        kind: SliderKind,
        ratio: f32,
        cx: &mut Context<Self>,
        force_preview: bool,
    ) {
        let ratio = ratio.clamp(0.0, 1.0);
        let Some(drag) = self.slider_drag.as_mut() else {
            return;
        };
        if drag.kind != kind {
            return;
        }
        if (drag.ratio - ratio).abs() < 0.0001 {
            return;
        }
        drag.ratio = ratio;
        if kind == SliderKind::Volume {
            self.preview_volume(volume_percent_from_ratio(ratio), force_preview);
        }
        cx.notify();
    }

    fn preview_volume(&mut self, percent: f64, force: bool) {
        let now = Instant::now();
        let due = force
            || self
                .volume_preview_last_at
                .map_or(true, |last| now.duration_since(last) >= VOLUME_PREVIEW_INTERVAL);
        if !due {
            return;
        }
        self.volume_preview_last_at = Some(now);
        self.engine.set_volume(percent.clamp(0.0, 100.0));
    }

    pub(super) fn finish_slider_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.slider_drag.take() else {
            return;
        };
        match drag.kind {
            SliderKind::Volume => {
                self.volume_preview_last_at = None;
                let percent = volume_percent_from_ratio(drag.ratio);
                self.set_volume(percent, cx);
            }
            SliderKind::Progress | SliderKind::MiniProgress => {
                let duration = self.engine.state().duration_secs;
                if duration > 0.0 {
                    let ratio = drag.ratio.clamp(0.0, 1.0);
                    let target = (ratio as f64 * duration).clamp(0.0, duration);
                    self.engine.seek_to(target);
                    self.save_queue();
                    log::info(format!(
                        "跳转播放进度：{target:.1} / {duration:.1} 秒"
                    ));
                    self.progress_hold = Some(ProgressHold {
                        ratio,
                        position_secs: target,
                        until: Instant::now() + PROGRESS_HOLD_WINDOW,
                    });
                }
                cx.notify();
            }
        }
    }

    /// 窗口失焦时收尾任何进行中的拖拽（音量/进度按当前值提交；排序拖拽取消未落位的本次拖动）。
    pub(super) fn finish_active_drags(&mut self, cx: &mut Context<Self>) {
        self.finish_slider_drag(cx);
        self.finish_bg_slider_drag(cx);
        self.cancel_playlist_drag_restore(cx);
    }
}

/// 在窗口层注册拖拽所需的鼠标移动/松开监听。
///
/// GPUI 元素上的 `on_mouse_move` 只在元素命中区域内触发；指针拖出窗口后命中测试失效，
/// 因此这里在 canvas paint 阶段调用 `window.on_mouse_event`，直接接收窗口捕获的全局事件。
/// 该监听只对下一帧生效，所以每帧渲染根节点时都重新挂载。
pub(super) fn window_drag_mouse_listeners(cx: &mut Context<MusicApp>) -> AnyElement {
    let entity = cx.entity();
    canvas(
        |_, _, _| {},
        move |_bounds, _prepaint, window, _cx| {
            let move_entity = entity.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                move_entity.update(cx, |this, cx| {
                    this.handle_root_mouse_move(event, cx);
                });
            });
            let up_entity = entity.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
                if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                    return;
                }
                up_entity.update(cx, |this, cx| {
                    this.handle_root_mouse_up(event, cx);
                });
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

fn music_one_progress_from_state(state: &PlayerState) -> (f32, f64, f64) {
    let duration = state.duration_secs.max(0.0);
    let position = state.position_secs.clamp(0.0, duration.max(0.0));
    let ratio = state.progress();
    (ratio, position, duration)
}

/// 渲染一个统一样式的滑块表面，调用方只需追加 `.flex_1()` 或 `.w(px(...))` 等尺寸样式。
#[allow(clippy::too_many_arguments)]
pub(super) fn slider_surface(
    id: &'static str,
    group: &'static str,
    kind: SliderKind,
    ratio: f32,
    dragging: bool,
    fill_color: u32,
    thumb_color: u32,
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
        .id(id)
        .group(group)
        .relative()
        .h(px(SLIDER_HEIGHT))
        .flex_none()
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                this.begin_slider_drag(kind, event, cx);
            }),
        )
        .child(
            div()
                .relative()
                .w_full()
                .h(px(4.))
                .group_hover(group, |style| style.h(px(6.)))
                .rounded_full()
                .bg(rgb(theme::PROGRESS_TRACK()))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(ratio))
                        .rounded_full()
                        .bg(rgb(fill_color)),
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
                .bg(rgb(thumb_color))
                .border_2()
                .border_color(rgb(theme::BG()))
                .opacity(if dragging { 1.0 } else { 0.0 })
                .group_hover(group, |style| style.opacity(1.0)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn ratio_maps_and_clamps_to_track() {
        let bounds = Bounds {
            origin: point(px(100.), px(0.)),
            size: size(px(200.), px(20.)),
        };
        assert_eq!(ratio_from_x(&bounds, px(100.)), Some(0.0));
        assert_eq!(ratio_from_x(&bounds, px(200.)), Some(0.5));
        assert_eq!(ratio_from_x(&bounds, px(300.)), Some(1.0));
        assert_eq!(ratio_from_x(&bounds, px(50.)), Some(0.0));
        assert_eq!(ratio_from_x(&bounds, px(400.)), Some(1.0));
    }

    #[test]
    fn zero_width_track_is_rejected() {
        let bounds = Bounds {
            origin: point(px(10.), px(0.)),
            size: size(px(0.), px(20.)),
        };
        assert_eq!(ratio_from_x(&bounds, px(10.)), None);
    }

    #[test]
    fn volume_percent_rounds_and_clamps() {
        assert_eq!(volume_percent_from_ratio(0.0), 0.0);
        assert_eq!(volume_percent_from_ratio(0.62), 62.0);
        assert_eq!(volume_percent_from_ratio(1.0), 100.0);
        assert_eq!(volume_percent_from_ratio(1.5), 100.0);
    }
}
