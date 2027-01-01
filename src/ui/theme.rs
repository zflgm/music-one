//! 运行时可切换的双主题色板：
//! - 深色：液态玻璃 01 · 石墨玻璃（GRAPHITE GLASS）
//! - 浅色：液态玻璃 03 · 晨雾珍珠（MORNING MIST）
//!
//! 旧界面大量使用 `rgb(theme::XXX())` 返回的不透明颜色；这里保留这套 API 以兼容
//! 弹窗、菜单等既有组件，同时为新的玻璃面板提供带透明度的 `Hsla` 与渐变辅助函数。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use gpui::{
    App, Background, Bounds, BoxShadow, Corners, Hsla, Pixels, RenderImage, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::*, px, rgb, size,
};

static LIGHT: AtomicBool = AtomicBool::new(false);
/// 默认环境光背景启用真实透镜采样；自定义壁纸暂不采样（壁纸对比度适配后续再做）。
static LENS_ACTIVE: AtomicBool = AtomicBool::new(true);

pub fn set_lens_active(active: bool) {
    LENS_ACTIVE.store(active, Ordering::Relaxed);
}
/// f32 位模式：玻璃通透度（默认 50，对应原先观感）。
static GLASS_TRANSPARENCY_BITS: AtomicU32 = AtomicU32::new(0x4248_0000);
/// f32 位模式：玻璃边缘高光强度（默认 50，对应原先观感）。
static GLASS_HIGHLIGHT_BITS: AtomicU32 = AtomicU32::new(0x4248_0000);

pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// 套用设置页里的玻璃参数；默认 50/50 保持当前视觉基线。
pub fn set_glass_tuning(transparency: f32, highlight: f32) {
    GLASS_TRANSPARENCY_BITS.store(transparency.clamp(0.0, 100.0).to_bits(), Ordering::Relaxed);
    GLASS_HIGHLIGHT_BITS.store(highlight.clamp(0.0, 100.0).to_bits(), Ordering::Relaxed);
}

fn glass_transparency() -> f32 {
    f32::from_bits(GLASS_TRANSPARENCY_BITS.load(Ordering::Relaxed)).clamp(0.0, 100.0)
}

fn glass_highlight() -> f32 {
    f32::from_bits(GLASS_HIGHLIGHT_BITS.load(Ordering::Relaxed)).clamp(0.0, 100.0)
}

/// 面板填充系数：默认 1.0；100% 通透 ≈ 0.30，0% 通透 ≈ 1.70。
fn glass_fill_factor() -> f32 {
    0.30 + 0.70 * ((100.0 - glass_transparency()) / 50.0).clamp(0.0, 2.0)
}

/// 边框/阴影高光系数：默认 1.0；0 强度 ≈ 0.25，100 强度 ≈ 1.75。
fn glass_highlight_factor() -> f32 {
    0.25 + 0.75 * (glass_highlight() / 50.0).clamp(0.0, 2.0)
}

fn pick(dark: u32, light: u32) -> u32 {
    if is_light() { light } else { dark }
}

fn pick_hsla(dark: Hsla, light: Hsla) -> Hsla {
    if is_light() { light } else { dark }
}

fn alpha(hex: u32, value: f32) -> Hsla {
    Hsla::from(rgb(hex)).opacity(value)
}

fn white(value: f32) -> Hsla {
    Hsla {
        h: 0.0,
        s: 0.0,
        l: 1.0,
        a: value,
    }
}

fn clamp01(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// 传统不透明色（导航、弹窗、菜单等旧组件继续使用）
// ---------------------------------------------------------------------------

#[allow(non_snake_case)]
pub fn BG() -> u32 {
    pick(0x0C0E14, 0xEEF2FA)
}
#[allow(non_snake_case)]
pub fn SURFACE() -> u32 {
    pick(0x1B1E29, 0xFFFFFF)
}
#[allow(non_snake_case)]
pub fn SURFACE_2() -> u32 {
    pick(0x272B39, 0xEFF3FB)
}
#[allow(non_snake_case)]
pub fn ROW_HOVER() -> u32 {
    pick(0x1D202B, 0xE8EDF6)
}
#[allow(non_snake_case)]
pub fn NAV_ACTIVE() -> u32 {
    pick(0x252131, 0xFFF0E9)
}
#[allow(non_snake_case)]
pub fn BORDER() -> u32 {
    pick(0x292D3B, 0xDCE3F0)
}
#[allow(non_snake_case)]
pub fn BORDER_SOFT() -> u32 {
    pick(0x20232E, 0xE6EBF4)
}

#[allow(non_snake_case)]
pub fn TEXT() -> u32 {
    pick(0xF4F6FA, 0x171A24)
}
#[allow(non_snake_case)]
pub fn TEXT_SECONDARY() -> u32 {
    pick(0xB0B3BC, 0x5E6068)
}
#[allow(non_snake_case)]
pub fn TEXT_MUTED() -> u32 {
    pick(0x777B84, 0x8F929B)
}

#[allow(non_snake_case)]
pub fn ACCENT() -> u32 {
    pick(0xFF4D7C, 0xF7673B)
}
#[allow(non_snake_case)]
pub fn ACCENT_HOVER() -> u32 {
    pick(0xFF7357, 0xFA8E5C)
}
#[allow(non_snake_case)]
pub fn ACCENT_SOFT() -> u32 {
    pick(0xFF80AB, 0xA93E1E)
}
#[allow(non_snake_case)]
pub fn ACCENT_DIM() -> u32 {
    pick(0x4D1B2D, 0xFCE3D7)
}

#[allow(non_snake_case)]
pub fn COVER_BG() -> u32 {
    pick(0x2B1C2A, 0xF6E5DF)
}
#[allow(non_snake_case)]
pub fn PROGRESS_TRACK() -> u32 {
    pick(0x3A3D4C, 0xD5DCEA)
}
#[allow(non_snake_case)]
pub fn KEYCAP_BG() -> u32 {
    pick(0x262938, 0xE8EDF7)
}

#[allow(non_snake_case)]
pub fn SUCCESS() -> u32 {
    pick(0x34D399, 0x159A6B)
}
#[allow(non_snake_case)]
pub fn DANGER() -> u32 {
    pick(0xF87171, 0xDC2626)
}
#[allow(non_snake_case)]
pub fn WARNING() -> u32 {
    pick(0xFBBF24, 0xB45309)
}

/// 当前主题下原生标题栏配色（保留给 DWM 边框/备用路径）。
pub fn titlebar_colors() -> (u32, u32) {
    if is_light() {
        (0x00F5F7FC, 0x00171A24)
    } else {
        (0x000C0E14, 0x00F4F6FA)
    }
}

// ---------------------------------------------------------------------------
// 液态玻璃 01 / 03：带透明度的玻璃材质
// ---------------------------------------------------------------------------

/// 应用窗口底层背景（135° 纵向渐变）。
pub fn app_background() -> Background {
    let (top, bottom) = if is_light() {
        (rgb(0xF4F7FD), rgb(0xD9E1F0))
    } else {
        (rgb(0x13161F), rgb(0x07080C))
    };
    linear_gradient(
        135.0,
        linear_color_stop(top, 0.0),
        linear_color_stop(bottom, 1.0),
    )
}

// ---------------------------------------------------------------------------
// 环境光背景与真实透镜采样（参考同版本 GPUI 0.3.0 的液态玻璃做法）
// ---------------------------------------------------------------------------

/// 运行时把一张环境光 SVG 栅格化一次；窗口背景与玻璃透镜共享同一张纹理。
fn backdrop(cx: &App) -> Option<&'static Arc<RenderImage>> {
    static LIGHT_MAP: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    static DARK_MAP: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    let light = is_light();
    let slot = if light { &LIGHT_MAP } else { &DARK_MAP };
    slot.get_or_init(|| {
        let (base, blue, violet, peach, ice) = if light {
            ("f5f6ff", "93baff", "c8aaf7", "ffb399", "abe0ff")
        } else {
            ("0c1020", "384d92", "59488a", "ad5655", "21507c")
        };
        let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="960" height="600">
          <defs>
            <radialGradient id="b"><stop stop-color="#{blue}"/><stop offset="1" stop-color="#{blue}" stop-opacity="0"/></radialGradient>
            <radialGradient id="p"><stop stop-color="#{peach}"/><stop offset="1" stop-color="#{peach}" stop-opacity="0"/></radialGradient>
            <radialGradient id="v"><stop stop-color="#{violet}"/><stop offset="1" stop-color="#{violet}" stop-opacity="0"/></radialGradient>
            <radialGradient id="i"><stop stop-color="#{ice}"/><stop offset="1" stop-color="#{ice}" stop-opacity="0"/></radialGradient>
          </defs>
          <rect width="960" height="600" fill="#{base}"/>
          <ellipse cx="180" cy="14" rx="390" ry="260" fill="url(#b)" opacity=".76"/>
          <ellipse cx="470" cy="4" rx="310" ry="240" fill="url(#v)" opacity=".5"/>
          <ellipse cx="700" cy="-30" rx="340" ry="220" fill="url(#p)" opacity=".78"/>
          <ellipse cx="965" cy="192" rx="330" ry="250" fill="url(#i)" opacity=".66"/>
          <ellipse cx="0" cy="215" rx="155" ry="156" fill="url(#p)" opacity=".68"/>
          <ellipse cx="80" cy="365" rx="178" ry="214" fill="url(#b)" opacity=".72"/>
          <ellipse cx="45" cy="600" rx="230" ry="132" fill="url(#v)" opacity=".8"/>
          <ellipse cx="340" cy="570" rx="220" ry="96" fill="url(#p)" opacity=".52"/>
          <ellipse cx="727" cy="558" rx="350" ry="158" fill="url(#b)" opacity=".68"/>
          <ellipse cx="949" cy="624" rx="162" ry="142" fill="url(#p)" opacity=".8"/>
          <defs>
            <linearGradient id="silk" x1="0" y1="0" x2="0" y2="1">
              <stop stop-color="#{ice}" stop-opacity="0"/>
              <stop offset=".45" stop-color="#{ice}" stop-opacity=".18"/>
              <stop offset=".57" stop-color="#ffffff" stop-opacity=".62"/>
              <stop offset=".64" stop-color="#{violet}" stop-opacity=".32"/>
              <stop offset="1" stop-color="#{violet}" stop-opacity="0"/>
            </linearGradient>
          </defs>
          <ellipse transform="translate(45 343) rotate(-32)" rx="198" ry="58" fill="url(#silk)" opacity=".69"/>
          <ellipse transform="translate(705 554) rotate(18)" rx="246" ry="53" fill="url(#silk)" opacity=".74"/>
          <ellipse transform="translate(246 537) rotate(-24)" rx="161" ry="38" fill="url(#silk)" opacity=".53"/>
        </svg>"##);
        cx.svg_renderer().render_single_frame(svg.as_bytes(), 1.).ok()
    }).as_ref()
}

/// 铺满窗口的环境光背景层（绝对定位，放在根节点最前面）。
pub fn ambient_light() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, _, window, cx| {
            if let Some(map) = backdrop(cx) {
                let _ =
                    window.paint_image(bounds, bounds, Corners::all(px(0.)), map.clone(), 0, false);
            }
        },
    )
    .absolute()
    .inset_0()
}

/// 圆弧截面 + 斯涅尔定律的横向光线偏移近似，t 从边缘 0 过渡到平板区域 1。
fn ray_offset(t: f32, depth: f32) -> f32 {
    let sin_in = (1. - t).clamp(0., 1.);
    let incidence = sin_in.asin();
    let transmission = (sin_in / 1.47).asin();
    depth * (incidence - transmission).tan()
}

/// 分层重新采样同一张背景纹理，只在圆角弧边产生放大与翻折，最后叠加亮边和指针高光。
fn paint_lens(bounds: Bounds<Pixels>, radius: f32, window: &mut Window, cx: &mut App) {
    if !LENS_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    let Some(map) = backdrop(cx) else { return };
    let viewport = window.viewport_size();
    let pointer = window.mouse_position();
    let center = bounds.center();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    if w < 4. || h < 4. {
        return;
    }
    let hf = glass_highlight_factor();
    let tilt_x = ((pointer.x - center.x).as_f32() / (w * 0.55)).clamp(-1., 1.);
    let tilt_y = ((pointer.y - center.y).as_f32() / (h * 0.55)).clamp(-1., 1.);
    let bevel = (radius * 0.48).min(16.);
    let steps = (bevel * window.scale_factor()).ceil().min(24.) as usize;
    for step in 0..=steps {
        let t = step as f32 / steps.max(1) as f32;
        let inset = bevel * t;
        let band = bounds.inset(px(inset));
        let curve = px((radius - inset - 1.).max(0.));
        let offset = ray_offset(t, bevel * 2.15);
        // 缩小取样范围会把面板内侧的光线拉向弧边；倾角随指针小幅变化。
        let sx = 1. + 2. * offset / w;
        let sy = 1. + 2. * offset / h;
        let shift = offset * 0.72 + 3.;
        let source = Bounds::new(
            point(
                center.x * (1. - sx) + px(tilt_x * shift),
                center.y * (1. - sy) + px(tilt_y * shift),
            ),
            size(viewport.width * sx, viewport.height * sy),
        );
        if window
            .paint_image(band, source, Corners::all(curve), map.clone(), 0, false)
            .is_err()
        {
            return;
        }
        // 入射角越小亮边越强；中部略微压暗形成玻璃厚度。
        let fresnel = (1. - t).powi(5);
        let shade = (t * std::f32::consts::PI).sin().powi(2);
        let near = ((fresnel * 203. + 9.) * hf).clamp(0., 255.) as u32;
        let far = ((shade * 49. + 4.) * hf).clamp(0., 255.) as u32;
        let light = linear_gradient(
            145. + tilt_x * 46. - tilt_y * 30.,
            linear_color_stop(gpui::rgba(0xffffff00 | near), 0.),
            linear_color_stop(gpui::rgba(0x394d9300 | far), 1.),
        );
        let _ = window.paint_quad(gpui::fill(band, light).corner_radii(curve));
        // 只在靠边的几像素叠加冷暖反光，不给正文区域染白。
        if inset < 5. {
            let edge = linear_gradient(
                114. + tilt_y * 38.,
                linear_color_stop(
                    gpui::rgba(if inset < 2. { 0xffffffb0 } else { 0x72cbff36 }),
                    0.,
                ),
                linear_color_stop(
                    gpui::rgba(if inset < 2. { 0x91eaff67 } else { 0xffafbb3d }),
                    1.,
                ),
            );
            let _ = window.paint_quad(gpui::fill(band, edge).corner_radii(curve));
        }
    }
    // 跟随指针的柔和光斑；深色下压低强度，避免变成白雾。
    static LIGHT_GLINT: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    static DARK_GLINT: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    let (glint, opacity) = if is_light() {
        (&LIGHT_GLINT, (0.9 * hf).min(1.0))
    } else {
        (&DARK_GLINT, (0.30 * hf).min(0.65))
    };
    let shine = glint.get_or_init(|| {
        cx.svg_renderer()
            .render_single_frame(
                format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" width="384" height="384">
        <defs><radialGradient id="g">
          <stop stop-color="#ffffff" stop-opacity=".82"/>
          <stop offset=".24" stop-color="#ffffff" stop-opacity=".47"/>
          <stop offset=".68" stop-color="#ccefff" stop-opacity=".21"/>
          <stop offset="1" stop-color="#ffffff" stop-opacity="0"/>
        </radialGradient></defs><circle cx="192" cy="192" r="88" opacity="{opacity}" fill="url(#g)"/></svg>"##
                )
                .as_bytes(),
                1.,
            )
            .ok()
    });
    if let Some(shine) = shine {
        let dx = (pointer.x - center.x).as_f32();
        let dy = (pointer.y - center.y).as_f32();
        if dx.abs() < w * 0.5 + 168. && dy.abs() < h * 0.5 + 168. {
            let span_x = w + 180.;
            let span_y = h + 180.;
            let area = Bounds::new(
                point(pointer.x - px(span_x), pointer.y - px(span_y)),
                size(px(span_x * 2.), px(span_y * 2.)),
            );
            let _ = window.paint_image(
                bounds,
                area,
                Corners::all(px((radius - 1.).max(0.))),
                shine.clone(),
                0,
                false,
            );
        }
    }
}

/// 覆盖在玻璃容器最上层的折射/反光层：调用方需要 `.relative()` 和 `.overflow_hidden()`，
/// 并把本元素作为第一个子元素放进容器。
pub fn reflection(radius: f32) -> impl IntoElement {
    let tint = if is_light() {
        linear_gradient(
            165.0,
            linear_color_stop(gpui::rgba(0xffffff58), 0.),
            linear_color_stop(gpui::rgba(0xfaffff22), 1.),
        )
    } else {
        linear_gradient(
            165.0,
            linear_color_stop(gpui::rgba(0xffffff16), 0.),
            linear_color_stop(gpui::rgba(0x10132670), 1.),
        )
    };
    div()
        .absolute()
        .inset_0()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    paint_lens(bounds, radius, window, cx);
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px((radius - 1.).max(0.)))
                .bg(tint)
                .border_1()
                .border_color(gpui::rgba(pick(0xffffff33, 0xffffff96))),
        )
}

pub const PANEL_RADIUS: f32 = 24.0;
pub const PLAYER_RADIUS: f32 = 22.0;

/// 蓝灰到深靛的透明玻璃底色：深色主题不再用白色叠加，避免发白发雾。
pub fn glass() -> Background {
    let factor = glass_fill_factor();
    if is_light() {
        linear_gradient(
            155.0,
            linear_color_stop(white(clamp01(0.71 * factor)), 0.0),
            linear_color_stop(white(clamp01(0.27 * factor)), 1.0),
        )
    } else {
        linear_gradient(
            155.0,
            linear_color_stop(
                Hsla::from(rgb(0x97A0C8)).opacity(clamp01(0.30 * factor)),
                0.0,
            ),
            linear_color_stop(
                Hsla::from(rgb(0x12162E)).opacity(clamp01(0.56 * factor)),
                1.0,
            ),
        )
    }
}

pub fn panel_background() -> Background {
    glass()
}

pub fn player_background() -> Background {
    glass()
}

pub fn glass_border() -> Hsla {
    let factor = glass_highlight_factor();
    pick_hsla(white(clamp01(0.34 * factor)), white(clamp01(0.96 * factor)))
}

pub fn glass_border_strong() -> Hsla {
    let factor = glass_highlight_factor();
    pick_hsla(white(clamp01(0.46 * factor)), white(clamp01(1.0 * factor)))
}

fn glass_shadow_layer(
    color: u32,
    opacity: f32,
    y: f32,
    blur: f32,
    spread: f32,
    inset: bool,
) -> BoxShadow {
    let shadow = BoxShadow::new(px(0.), px(y), alpha(color, clamp01(opacity)))
        .blur_radius(px(blur))
        .spread_radius(px(spread));
    if inset { shadow.inset() } else { shadow }
}

/// 外层深投影 + 顶部亮棱 + 底部冷反光；不再叠加一层大面积白色内雾。
pub fn panel_shadow() -> Vec<BoxShadow> {
    let hf = glass_highlight_factor();
    if is_light() {
        vec![
            glass_shadow_layer(0x415291, 0.30, 9., 22., -3., false),
            glass_shadow_layer(0x6B75AE, 0.26, 2., 6., -1., false),
            glass_shadow_layer(0xFFFFFF, 0.88 * hf, 2., 4., 0., true),
            glass_shadow_layer(0xFFFFFF, 0.68 * hf, -3., 9., 0., true),
        ]
    } else {
        vec![
            glass_shadow_layer(0x000010, 0.48, 9., 22., -3., false),
            glass_shadow_layer(0x030619, 0.38, 2., 6., -1., false),
            glass_shadow_layer(0xFFFFFF, 0.36 * hf, 2., 4., 0., true),
            glass_shadow_layer(0xA3BAFF, 0.18 * hf, -3., 9., 0., true),
        ]
    }
}

pub fn player_shadow() -> Vec<BoxShadow> {
    let hf = glass_highlight_factor();
    if is_light() {
        vec![
            glass_shadow_layer(0x415291, 0.34, 12., 26., -4., false),
            glass_shadow_layer(0x6B75AE, 0.28, 3., 7., -1., false),
            glass_shadow_layer(0xFFFFFF, 0.92 * hf, 2., 4., 0., true),
            glass_shadow_layer(0xFFFFFF, 0.72 * hf, -3., 10., 0., true),
        ]
    } else {
        vec![
            glass_shadow_layer(0x000010, 0.58, 12., 26., -4., false),
            glass_shadow_layer(0x030619, 0.46, 3., 7., -1., false),
            glass_shadow_layer(0xFFFFFF, 0.40 * hf, 2., 4., 0., true),
            glass_shadow_layer(0xA3BAFF, 0.20 * hf, -3., 10., 0., true),
        ]
    }
}

/// 小按钮、搜索框、状态卡等轻量玻璃表面。
pub fn subtle_surface() -> Background {
    if is_light() {
        linear_gradient(
            180.0,
            linear_color_stop(white(0.58), 0.0),
            linear_color_stop(white(0.42), 1.0),
        )
    } else {
        linear_gradient(
            180.0,
            linear_color_stop(Hsla::from(rgb(0x8E98C2)).opacity(0.16), 0.0),
            linear_color_stop(Hsla::from(rgb(0x141A32)).opacity(0.34), 1.0),
        )
    }
}

pub fn card_bg() -> Hsla {
    pick_hsla(white(0.035), white(0.46))
}

pub fn window_bg() -> Hsla {
    pick_hsla(white(0.045), white(0.58))
}

pub fn hover_bg() -> Hsla {
    pick_hsla(white(0.038), alpha(0x171A24, 0.035))
}

pub fn hover_bg_strong() -> Hsla {
    pick_hsla(white(0.09), alpha(0x171A24, 0.07))
}

pub fn line_color() -> Hsla {
    pick_hsla(white(0.06), alpha(0x171A24, 0.065))
}

pub fn pill_bg() -> Hsla {
    pick_hsla(white(0.055), white(0.60))
}

pub fn pill_border() -> Hsla {
    pick_hsla(white(0.085), white(0.92))
}

pub fn text_primary_hsla() -> Hsla {
    pick_hsla(Hsla::from(rgb(0xF4F6FA)), Hsla::from(rgb(0x171A24)))
}

pub fn text_secondary_hsla() -> Hsla {
    pick_hsla(alpha(0xF4F6FA, 0.72), alpha(0x171A24, 0.66))
}

pub fn text_muted_hsla() -> Hsla {
    pick_hsla(alpha(0xF4F6FA, 0.46), alpha(0x171A24, 0.44))
}

pub fn text_faint_hsla() -> Hsla {
    pick_hsla(alpha(0xF4F6FA, 0.28), alpha(0x171A24, 0.27))
}

pub fn accent_hsla() -> Hsla {
    if is_light() {
        Hsla::from(rgb(0xF7673B))
    } else {
        Hsla::from(rgb(0xFF4D7C))
    }
}

pub fn accent_2_hsla() -> Hsla {
    if is_light() {
        Hsla::from(rgb(0xFAAD4C))
    } else {
        Hsla::from(rgb(0xFF7357))
    }
}

pub fn accent_text_hsla() -> Hsla {
    if is_light() {
        Hsla::from(rgb(0xA93E1E))
    } else {
        Hsla::from(rgb(0xFF80AB))
    }
}

pub fn accent_soft() -> Hsla {
    if is_light() {
        Hsla::from(rgb(0xF7673B)).opacity(0.10)
    } else {
        Hsla::from(rgb(0xFF4D7C)).opacity(0.13)
    }
}

pub fn accent_soft_background() -> Background {
    let color = accent_soft();
    linear_gradient(
        180.0,
        linear_color_stop(color, 0.0),
        linear_color_stop(color, 1.0),
    )
}

pub fn accent_border() -> Hsla {
    if is_light() {
        Hsla::from(rgb(0xF7673B)).opacity(0.25)
    } else {
        Hsla::from(rgb(0xFF4D7C)).opacity(0.28)
    }
}

/// 当前歌曲行：左侧强调色淡染，向右渐隐。
pub fn row_active_background() -> Background {
    let (left, right) = if is_light() {
        (
            Hsla::from(rgb(0xF7673B)).opacity(0.12),
            white(0.38),
        )
    } else {
        (
            Hsla::from(rgb(0xFF4D7C)).opacity(0.16),
            white(0.02),
        )
    };
    linear_gradient(
        90.0,
        linear_color_stop(left, 0.0),
        linear_color_stop(right, 1.0),
    )
}

pub fn row_active_border() -> Hsla {
    if is_light() {
        white(0.92)
    } else {
        Hsla::from(rgb(0xFF4D7C)).opacity(0.24)
    }
}

/// 导航选中态：左侧白/暖色高光，右侧略带强调色。
pub fn nav_active_background() -> Background {
    let (left, right) = if is_light() {
        (
            white(0.92),
            Hsla::from(rgb(0xF7673B)).opacity(0.08),
        )
    } else {
        (
            white(0.10),
            Hsla::from(rgb(0xFF4D7C)).opacity(0.085),
        )
    };
    linear_gradient(
        90.0,
        linear_color_stop(left, 0.0),
        linear_color_stop(right, 1.0),
    )
}

pub fn nav_active_border() -> Hsla {
    pick_hsla(white(0.13), white(0.95))
}

pub fn accent_gradient() -> Background {
    linear_gradient(
        120.0,
        linear_color_stop(accent_hsla(), 0.0),
        linear_color_stop(accent_2_hsla(), 1.0),
    )
}

pub fn accent_play_gradient() -> Background {
    linear_gradient(
        135.0,
        linear_color_stop(accent_hsla(), 0.0),
        linear_color_stop(accent_2_hsla(), 1.0),
    )
}

pub fn accent_glow() -> Vec<BoxShadow> {
    let color = if is_light() {
        Hsla::from(rgb(0xF7673B)).opacity(0.24)
    } else {
        Hsla::from(rgb(0xFF4D7C)).opacity(0.30)
    };
    vec![BoxShadow::new(px(0.), px(8.), color).blur_radius(px(22.))]
}

pub fn logo_gradient() -> Background {
    linear_gradient(
        145.0,
        linear_color_stop(rgb(0xFF6B7B), 0.0),
        linear_color_stop(rgb(0xF03A5F), 1.0),
    )
}

pub fn playlist_thumb_gradient() -> Background {
    if is_light() {
        linear_gradient(
            140.0,
            linear_color_stop(rgb(0xFFB38C), 0.0),
            linear_color_stop(rgb(0x9C8CF4), 1.0),
        )
    } else {
        linear_gradient(
            140.0,
            linear_color_stop(rgb(0xFF8A5B), 0.0),
            linear_color_stop(rgb(0x7C3AED), 1.0),
        )
    }
}

/// 歌单详情的大封面（184×184 的渐变块）。
pub fn hero_cover_gradient() -> Background {
    if is_light() {
        linear_gradient(
            140.0,
            linear_color_stop(rgb(0xFFB38C), 0.0),
            linear_color_stop(rgb(0x9C8CF4), 1.0),
        )
    } else {
        linear_gradient(
            140.0,
            linear_color_stop(rgb(0xFF7A4D), 0.0),
            linear_color_stop(rgb(0xB92BD1), 1.0),
        )
    }
}

pub fn cover_sheen() -> Background {
    linear_gradient(
        180.0,
        linear_color_stop(white(0.18), 0.0),
        linear_color_stop(white(0.0), 1.0),
    )
}

pub fn watermark_color() -> Hsla {
    pick_hsla(white(0.05), alpha(0x171A24, 0.05))
}
