//! 主题与视觉 Token 的唯一来源。
//!
//! 分三层：
//! 1. `m3`：Google Material Design 3 基线色板、字体层级与形状刻度（规范参考值）；
//! 2. `palette`：MOSSC 当前使用的冰蓝亚克力语义色（所有自绘 GPUI 元素只引用这里）；
//! 3. `apply_theme` / `glass`：把同一套 Token 注入 GPUI Kit 组件主题。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{OnceLock, RwLock};

use gpui_kit::component::theme::try_parse_color;
use gpui_kit::component::Theme;
use gpui_kit::*;
use mossc_app::extensions::THEME_COLOR_KEYS;
use mossc_app::ThemePackageInfo;

static DARK_THEME: AtomicBool = AtomicBool::new(false);

/// 白底浅色主题的强调色变体：0=蓝色（默认）/1=紫色/2=红色/3=绿色。
static LIGHT_VARIANT: AtomicU8 = AtomicU8::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LightVariant {
    Blue = 0,
    Purple = 1,
    Red = 2,
    Green = 3,
}

impl LightVariant {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => LightVariant::Purple,
            2 => LightVariant::Red,
            3 => LightVariant::Green,
            _ => LightVariant::Blue,
        }
    }
}

fn builtin_light_variant(theme: &str) -> Option<LightVariant> {
    match theme.trim().to_ascii_lowercase().as_str() {
        "blue" | "light" | "蓝色" | "浅色" | "" => Some(LightVariant::Blue),
        "purple" | "紫色" => Some(LightVariant::Purple),
        "red" | "红色" => Some(LightVariant::Red),
        "green" | "绿色" => Some(LightVariant::Green),
        _ => None,
    }
}

/// 紫/红/绿三套白底浅色主题的强调色 Token 覆盖；蓝色直接使用色板里的默认浅色值。
fn variant_light_override(variant: LightVariant, key: &str) -> Option<u32> {
    let table: &[(&str, u32)] = match variant {
        LightVariant::Blue => return None,
        LightVariant::Purple => &[
            ("ACCENT_COLOR", 0x7C3AED),
            ("ACCENT_HOVER", 0x8B5CF6),
            ("ACCENT_ACTIVE", 0x6D28D9),
            ("SELECT_BAR", 0x7C3AED),
            ("SELECT_BG", 0xEDE9FE),
            ("SELECT_STRONG", 0xDDD6FE),
            ("HOVER", 0xF5F3FF),
            ("CYAN_BG", 0xEDE9FE),
            ("CYAN_BAR", 0x7C3AED),
            ("ON_TINT", 0x4C1D95),
            ("ON_SELECT", 0x4C1D95),
            ("ACRYLIC_LEFT", 0xE4D9FE),
            ("ACRYLIC_RIGHT", 0xF5F0FF),
            ("THUMB_BG", 0xB9A3EC),
            ("OUTLINE", 0x6B6480),
            ("COL_GUIDE", 0x6B6480),
            ("LOCK_ACCENT", 0xC4B5FD),
        ],
        LightVariant::Red => &[
            ("ACCENT_COLOR", 0xDC2626),
            ("ACCENT_HOVER", 0xEF4444),
            ("ACCENT_ACTIVE", 0xB91C1C),
            ("SELECT_BAR", 0xDC2626),
            ("SELECT_BG", 0xFEE2E2),
            ("SELECT_STRONG", 0xFECACA),
            ("HOVER", 0xFEF2F2),
            ("CYAN_BG", 0xFEE2E2),
            ("CYAN_BAR", 0xDC2626),
            ("ON_TINT", 0x7F1D1D),
            ("ON_SELECT", 0x7F1D1D),
            ("ACRYLIC_LEFT", 0xFAD4D4),
            ("ACRYLIC_RIGHT", 0xFFF1F1),
            ("THUMB_BG", 0xEBA0A0),
            ("OUTLINE", 0x806666),
            ("COL_GUIDE", 0x806666),
            ("LOCK_ACCENT", 0xFCA5A5),
        ],
        LightVariant::Green => &[
            ("ACCENT_COLOR", 0x16A34A),
            ("ACCENT_HOVER", 0x22C55E),
            ("ACCENT_ACTIVE", 0x15803D),
            ("SELECT_BAR", 0x16A34A),
            ("SELECT_BG", 0xDCFCE7),
            ("SELECT_STRONG", 0xBBF7D0),
            ("HOVER", 0xF0FDF4),
            ("CYAN_BG", 0xDCFCE7),
            ("CYAN_BAR", 0x16A34A),
            ("ON_TINT", 0x14532D),
            ("ON_SELECT", 0x14532D),
            ("ACRYLIC_LEFT", 0xD2F5DF),
            ("ACRYLIC_RIGHT", 0xF0FCF5),
            ("THUMB_BG", 0x8FD9AA),
            ("OUTLINE", 0x5F7A6A),
            ("COL_GUIDE", 0x5F7A6A),
            ("LOCK_ACCENT", 0x86EFAC),
        ],
    };
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn custom_palette() -> &'static RwLock<Option<HashMap<&'static str, u32>>> {
    static CELL: OnceLock<RwLock<Option<HashMap<&'static str, u32>>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(None))
}

/// 设置当前主题模式（`dark = true` 为深色亚克力）。
pub fn set_dark_theme(dark: bool) {
    DARK_THEME.store(dark, Ordering::Relaxed);
}

pub fn is_dark_theme() -> bool {
    DARK_THEME.load(Ordering::Relaxed)
}

/// 根据 `state.theme`（`blue` / `purple` / `red` / `green` / `dark` / 兼容旧值 `light` /
/// 已安装主题包 id）应用主题：设置明暗基调、白底浅色强调色变体，并把外部主题包的
/// `[colors]` 写入动态色板覆盖层。返回最终是否为深色基调（供同步 GPUI Kit 主题）。
pub fn apply_theme_selection(theme: &str, packages: &[ThemePackageInfo]) -> bool {
    let (dark, variant, custom) = if theme.trim().eq_ignore_ascii_case("dark") {
        (true, LightVariant::Blue, None)
    } else if let Some(v) = builtin_light_variant(theme) {
        (false, v, None)
    } else if let Some(pkg) = packages.iter().find(|p| p.id == theme) {
        let mut map = HashMap::new();
        for (key, value) in &pkg.colors {
            if let Some(static_key) = THEME_COLOR_KEYS.iter().find(|k| **k == key.as_str()) {
                map.insert(*static_key, *value);
            }
        }
        (
            pkg.base == "dark",
            LightVariant::Blue,
            if map.is_empty() { None } else { Some(map) },
        )
    } else {
        (false, LightVariant::Blue, None)
    };
    set_dark_theme(dark);
    LIGHT_VARIANT.store(variant as u8, Ordering::Relaxed);
    if let Ok(mut guard) = custom_palette().write() {
        *guard = custom;
    }
    dark
}

/// 色板取值入口：外部主题覆盖值优先；浅色时优先使用紫/红/绿变体覆盖，否则按内置浅/深值。
#[inline]
pub fn palette_color(key: &'static str, light: u32, dark: u32) -> u32 {
    if let Ok(guard) = custom_palette().read() {
        if let Some(map) = guard.as_ref() {
            if let Some(&value) = map.get(key) {
                return value;
            }
        }
    }
    if is_dark_theme() {
        return dark;
    }
    let variant = LightVariant::from_u8(LIGHT_VARIANT.load(Ordering::Relaxed));
    variant_light_override(variant, key).unwrap_or(light)
}

/// 同步 GPUI Kit 组件主题：先切换浅/深模式（会加载该模式注册的主题），
/// 再用 MOSSC 动态色板覆盖组件 Token，确保圆角、字体与语义色一致。
pub fn sync_gpui_theme(cx: &mut App, dark: bool) {
    use gpui_kit::component::ThemeMode;
    let mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if Theme::global(cx).mode != mode {
        Theme::update(cx, |theme| theme.mode = mode);
    }
    Theme::update(cx, apply_theme);
}

/// Google Material Design 3 基线浅色配色、字体层级与形状 Token。
///
/// 颜色采用 Material 3 baseline light scheme；success / warning / info 是面向
/// 模组冲突与运行状态的扩展语义色，均保持容器色 + 深色前景的可读对比度。
pub mod m3 {
    // ── 主色 / 次色 / 第三色（Material 3 baseline light）
    pub const PRIMARY: u32 = 0x6750A4;
    pub const ON_PRIMARY: u32 = 0xFFFFFF;
    pub const PRIMARY_CONTAINER: u32 = 0xEADDFF;
    pub const ON_PRIMARY_CONTAINER: u32 = 0x21005D;

    pub const SECONDARY: u32 = 0x625B71;
    pub const ON_SECONDARY: u32 = 0xFFFFFF;
    pub const SECONDARY_CONTAINER: u32 = 0xE8DEF8;
    pub const ON_SECONDARY_CONTAINER: u32 = 0x1D192B;

    pub const TERTIARY: u32 = 0x7D5260;
    pub const ON_TERTIARY: u32 = 0xFFFFFF;
    pub const TERTIARY_CONTAINER: u32 = 0xFFD8E4;
    pub const ON_TERTIARY_CONTAINER: u32 = 0x31111D;

    // ── 错误与扩展语义色
    pub const ERROR: u32 = 0xB3261E;
    pub const ON_ERROR: u32 = 0xFFFFFF;
    pub const ERROR_CONTAINER: u32 = 0xF9DEDC;
    pub const ON_ERROR_CONTAINER: u32 = 0x410E0B;

    pub const SUCCESS: u32 = 0x2E6C4A;
    pub const ON_SUCCESS: u32 = 0xFFFFFF;
    pub const SUCCESS_CONTAINER: u32 = 0xDCF3E4;

    pub const WARNING: u32 = 0x8A4F00;
    pub const ON_WARNING: u32 = 0xFFFFFF;
    pub const WARNING_CONTAINER: u32 = 0xFFE7CF;

    pub const INFO: u32 = 0x0061A4;
    pub const ON_INFO: u32 = 0xFFFFFF;
    pub const INFO_CONTAINER: u32 = 0xD7E8FF;

    // ── 表面与描边（Material 3 tonal surfaces）
    pub const SURFACE: u32 = 0xFEF7FF;
    pub const ON_SURFACE: u32 = 0x1D1B20;
    pub const SURFACE_VARIANT: u32 = 0xE7E0EC;
    pub const ON_SURFACE_VARIANT: u32 = 0x49454F;
    pub const SURFACE_DIM: u32 = 0xDED8E1;
    pub const SURFACE_BRIGHT: u32 = 0xFEF7FF;
    pub const SURFACE_CONTAINER_LOWEST: u32 = 0xFFFFFF;
    pub const SURFACE_CONTAINER_LOW: u32 = 0xF7F2FA;
    pub const SURFACE_CONTAINER: u32 = 0xF3EDF7;
    pub const SURFACE_CONTAINER_HIGH: u32 = 0xECE6F0;
    pub const SURFACE_CONTAINER_HIGHEST: u32 = 0xE6E0E9;
    pub const OUTLINE: u32 = 0x79747E;
    pub const OUTLINE_VARIANT: u32 = 0xCAC4D0;

    pub const INVERSE_SURFACE: u32 = 0x322F35;
    pub const INVERSE_ON_SURFACE: u32 = 0xF5EFF7;
    pub const INVERSE_PRIMARY: u32 = 0xD0BCFF;

    // ── Material 3 type scale（正文/标题/标签常用级）
    pub const FONT_FAMILY: &str = "Microsoft YaHei UI";
    pub const MONO_FONT_FAMILY: &str = "Consolas";
    pub const TYPE_DISPLAY_S: f32 = 36.;
    pub const TYPE_HEADLINE_S: f32 = 24.;
    pub const TYPE_HEADLINE_M: f32 = 28.;
    pub const TYPE_TITLE_L: f32 = 22.;
    pub const TYPE_TITLE_M: f32 = 16.;
    pub const TYPE_TITLE_S: f32 = 14.;
    pub const TYPE_BODY_L: f32 = 16.;
    pub const TYPE_BODY_M: f32 = 14.;
    pub const TYPE_BODY_S: f32 = 12.;
    pub const TYPE_LABEL_L: f32 = 14.;
    pub const TYPE_LABEL_M: f32 = 12.;
    pub const TYPE_LABEL_S: f32 = 11.;

    // ── Material 3 shape scale
    pub const SHAPE_XS: f32 = 4.;
    pub const SHAPE_S: f32 = 8.;
    pub const SHAPE_M: f32 = 12.;
    pub const SHAPE_L: f32 = 16.;
    pub const SHAPE_XL: f32 = 28.;
    pub const SHAPE_FULL: f32 = 999.;

    // ── Motion tokens（单位毫秒；统一 ease-out-quint，短促、可打断、低占用）
    /// 轻量按压/指针反馈。
    pub const DUR_INSTANT: u64 = 110;
    /// 浮层（下拉、统计卡）弹出。
    pub const DUR_OVERLAY: u64 = 150;
    /// 标签页切换、内容入场。
    pub const DUR_CONTENT: u64 = 190;
    /// 滚动条滑出/收拢。
    pub const DUR_SCROLLBAR: u64 = 190;
    /// 全窗口/锁定页首次淡入。
    pub const DUR_ENTRANCE: u64 = 260;
}

/// MOSSC 冰蓝亚克力语义色：所有自绘 GPUI 元素只从这里取色；按当前主题模式动态返回
/// 浅色/深色值。调用方统一写 `NAME()`。
pub mod palette {
    #![allow(non_snake_case)]
    macro_rules! palette_colors {
        ($($name:ident => ($light:expr, $dark:expr)),* $(,)?) => {
            $(
                #[inline]
                pub fn $name() -> u32 {
                    crate::theme::palette_color(stringify!($name), $light, $dark)
                }
            )*
        };
    }
    palette_colors! {
        PANE => (0xFFFFFF, 0x0F1722),
        // 玻璃面板高光/描边：浅色为纯白高光，深色为冷蓝灰，避免深色模式出现生硬白线。
        GLASS_HI => (0xFFFFFF, 0x5C7A99),
        SURFACE => (0xF8FAFC, 0x151F2B),
        PANEL => (0xFFFFFF, 0x1A2532),
        SURFACE_LOW => (0xF1F5F9, 0x1E2A38),
        BORDER => (0xCBD5E1, 0x33465B),
        SCRIM => (0x0F172A, 0x000000),
        BORDER_SOFT => (0xE2E8F0, 0x293A4C),
        TEXT => (0x0F172A, 0xEAF2FB),
        MUTED => (0x64748B, 0x9FB0C3),
        HOVER => (0xEFF6FF, 0x263647),
        SELECT_BG => (0xDBEAFE, 0x2B4260),
        SELECT_BAR => (0x2563EB, 0x6FA8DC),
        SELECT_STRONG => (0xBFDBFE, 0x355477),
        GREEN_BG => (0xD8F0E2, 0x1E3B2E),
        GREEN_BAR => (0x2E7A55, 0x4FA97B),
        GREEN_HOVER => (0x266849, 0x62BC8E),
        GREEN_ACTIVE => (0x1E543B, 0x3E8F66),
        ORANGE_BG => (0xFDE9D2, 0x3D2E1C),
        ORANGE_BAR => (0x9A5B16, 0xD69A55),
        OVERWRITE_BG => (0xFFF1D4, 0x3A2E18),
        OVERWRITE_MID => (0xF8D28A, 0x6B5226),
        OVERWRITE_GLOW => (0xEDA233, 0xC8923E),
        OVERWRITE_DEEP => (0x7A4308, 0xF0C98A),
        OVERWRITE_SHINE => (0xFFFBF2, 0x4A3B20),
        OVERWRITE_BORDER => (0xD59633, 0x8A6A32),
        CYAN_BG => (0xDBEAFE, 0x22384D),
        CYAN_BAR => (0x2563EB, 0x5E9ED6),
        TERTIARY_BG => (0xFBE2CF, 0x3E2C22),
        TERTIARY_BAR => (0xA2663A, 0xC08B67),
        DANGER => (0xB91C1C, 0xE0736B),
        DANGER_CONTAINER => (0xFEE2E2, 0x452424),
        DANGER_HOVER => (0xDC2626, 0xEC857D),
        DANGER_ACTIVE => (0x991B1B, 0xC85F58),
        WARN => (0x8F5312, 0xE0A55A),
        WARN_CONTAINER => (0xFDE9D2, 0x4A3620),
        WARN_HOVER => (0x7A4510, 0xE9B472),
        WARN_ACTIVE => (0x61360B, 0xC9944C),
        THUMB_BG => (0x93B4E8, 0x4D6077),
        OUTLINE => (0x64748B, 0x87A0B8),
        ON_PRIMARY => (0xFFFFFF, 0xFFFFFF),
        ON_TINT => (0x1E3A8A, 0xDCEBFA),
        ON_SELECT => (0x1E3A8A, 0xEAF2FB),
        ACCENT_COLOR => (0x2563EB, 0x68A9E6),
        ACCENT_HOVER => (0x3B82F6, 0x7BB8EE),
        ACCENT_ACTIVE => (0x1D4ED8, 0x5594D1),
        ACRYLIC_LEFT => (0xD6E6FF, 0x152231),
        ACRYLIC_RIGHT => (0xF2F7FF, 0x2B2030),
        ROW_LINE => (0xE2E8F0, 0x2B3B4D),
        COL_GUIDE => (0x64748B, 0x87A0B8),
        CANVAS_COLOR => (0xFFFFFF, 0x0F1722),
        LOCK_SURFACE => (0x1E293B, 0x0B1118),
        LOCK_TEXT => (0xF8FAFC, 0xEAF2FB),
        LOCK_ACCENT => (0x93C5FD, 0x8CC4F0),
    }
}

/// 把 6 位 RGB 十六进制色转为带透明度的 GPUI 颜色（亚克力层用）。
pub fn glass(hex: u32, alpha: u32) -> Rgba {
    let r = ((hex >> 16) & 0xFF) as f32 / 255.;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.;
    let b = (hex & 0xFF) as f32 / 255.;
    Rgba { r, g, b, a: alpha.min(255) as f32 / 255. }
}

fn theme_color(hex: u32) -> Hsla {
    try_parse_color(&format!("#{hex:06X}")).expect("内置主题色必须是合法 HEX")
}

/// 把同一套冰蓝亚克力 Token 注入 GPUI Kit 组件主题（Button / Input / Dialog / Menu 等），
/// 同时沿用 Material 3 的字体与形状刻度。
pub fn apply_theme(theme: &mut Theme) {
    use palette as p;
    let c = theme_color;

    theme.font_family = m3::FONT_FAMILY.into();
    theme.font_size = px(m3::TYPE_BODY_M);
    theme.mono_font_family = m3::MONO_FONT_FAMILY.into();
    theme.mono_font_size = px(m3::TYPE_BODY_S);
    theme.radius = px(m3::SHAPE_M);
    theme.radius_lg = px(m3::SHAPE_XL);

    let colors = &mut theme.colors;
    colors.background = c(p::PANE());
    colors.foreground = c(p::TEXT());
    colors.border = c(p::BORDER());
    colors.input = c(p::OUTLINE());
    colors.ring = c(p::ACCENT_COLOR());
    colors.caret = c(p::ACCENT_COLOR());
    colors.selection = c(p::SELECT_BG());
    colors.muted = c(p::BORDER_SOFT());
    colors.muted_foreground = c(p::MUTED());
    colors.popover = c(p::PANEL());
    colors.popover_foreground = c(p::TEXT());
    colors.group_box = c(p::SURFACE_LOW());
    colors.group_box_foreground = c(p::TEXT());

    colors.primary = c(p::ACCENT_COLOR());
    colors.primary_hover = c(p::ACCENT_HOVER());
    colors.primary_active = c(p::ACCENT_ACTIVE());
    colors.primary_foreground = c(p::ON_PRIMARY());
    colors.progress_bar = c(p::ACCENT_COLOR());

    colors.secondary = c(p::BORDER_SOFT());
    colors.secondary_hover = c(p::HOVER());
    colors.secondary_active = c(p::SELECT_BG());
    colors.secondary_foreground = c(p::TEXT());
    colors.accent = c(p::CYAN_BG());
    colors.accent_foreground = c(p::ON_TINT());

    colors.danger = c(p::DANGER());
    colors.danger_hover = c(p::DANGER_HOVER());
    colors.danger_active = c(p::DANGER_ACTIVE());
    colors.danger_foreground = c(p::ON_PRIMARY());
    colors.warning = c(p::WARN());
    colors.warning_hover = c(p::WARN_HOVER());
    colors.warning_active = c(p::WARN_ACTIVE());
    colors.warning_foreground = c(p::ON_PRIMARY());
    colors.success = c(p::GREEN_BAR());
    colors.success_hover = c(p::GREEN_HOVER());
    colors.success_active = c(p::GREEN_ACTIVE());
    colors.success_foreground = c(p::ON_PRIMARY());
    colors.info = c(p::SELECT_BAR());
    colors.info_hover = c(p::ACCENT_ACTIVE());
    colors.info_active = c(p::ACCENT_ACTIVE());
    colors.info_foreground = c(p::ON_PRIMARY());

    colors.button = c(p::SURFACE_LOW());
    colors.button_hover = c(p::HOVER());
    colors.button_active = c(p::SELECT_BG());
    colors.button_foreground = c(p::TEXT());
    colors.button_primary = c(p::ACCENT_COLOR());
    colors.button_primary_hover = c(p::ACCENT_HOVER());
    colors.button_primary_active = c(p::ACCENT_ACTIVE());
    colors.button_primary_foreground = c(p::ON_PRIMARY());
    colors.button_secondary = c(p::CYAN_BG());
    colors.button_secondary_hover = c(p::SELECT_BG());
    colors.button_secondary_active = c(p::SELECT_STRONG());
    colors.button_secondary_foreground = c(p::ON_TINT());
    colors.button_danger = c(p::DANGER());
    colors.button_danger_hover = c(p::DANGER_HOVER());
    colors.button_danger_active = c(p::DANGER_ACTIVE());
    colors.button_danger_foreground = c(p::ON_PRIMARY());
    colors.button_warning = c(p::WARN());
    colors.button_warning_hover = c(p::WARN_HOVER());
    colors.button_warning_active = c(p::WARN_ACTIVE());
    colors.button_warning_foreground = c(p::ON_PRIMARY());
    colors.button_success = c(p::GREEN_BAR());
    colors.button_success_hover = c(p::GREEN_HOVER());
    colors.button_success_active = c(p::GREEN_ACTIVE());
    colors.button_success_foreground = c(p::ON_PRIMARY());
    colors.button_info = c(p::SELECT_BAR());
    colors.button_info_hover = c(p::ACCENT_ACTIVE());
    colors.button_info_active = c(p::ACCENT_ACTIVE());
    colors.button_info_foreground = c(p::ON_PRIMARY());

    colors.link = c(p::ACCENT_COLOR());
    colors.link_hover = c(p::ACCENT_HOVER());
    colors.link_active = c(p::ACCENT_ACTIVE());

    colors.list = c(p::PANEL());
    colors.list_hover = c(p::SURFACE_LOW());
    colors.list_active = c(p::SELECT_BG());
    colors.list_active_border = c(p::ACCENT_COLOR());
    colors.list_even = c(p::PANEL());
    colors.list_head = c(p::SURFACE_LOW());
    colors.list_highlight_foreground = c(p::ACCENT_COLOR());

    colors.table = c(p::PANEL());
    colors.table_hover = c(p::SURFACE_LOW());
    colors.table_active = c(p::SELECT_BG());
    colors.table_active_border = c(p::ACCENT_COLOR());
    colors.table_even = c(p::PANEL());
    colors.table_head = c(p::SURFACE_LOW());
    colors.table_head_foreground = c(p::MUTED());
    colors.table_foot = c(p::SURFACE_LOW());
    colors.table_foot_foreground = c(p::MUTED());
    colors.table_row_border = c(p::BORDER_SOFT());

    colors.tab = c(p::PANEL());
    colors.tab_bar = c(p::SURFACE_LOW());
    colors.tab_active = c(p::CYAN_BG());
    colors.tab_active_foreground = c(p::ON_TINT());
    colors.tab_foreground = c(p::MUTED());
    colors.tab_bar_segmented = c(p::BORDER_SOFT());

    colors.sidebar = c(p::SURFACE_LOW());
    colors.sidebar_border = c(p::BORDER());
    colors.sidebar_foreground = c(p::TEXT());
    colors.sidebar_accent = c(p::CYAN_BG());
    colors.sidebar_accent_foreground = c(p::ON_TINT());
    colors.sidebar_primary = c(p::ACCENT_COLOR());
    colors.sidebar_primary_foreground = c(p::ON_PRIMARY());

    colors.title_bar = c(p::SURFACE_LOW());
    colors.title_bar_border = c(p::BORDER());
    colors.status_bar = c(p::SURFACE_LOW());
    colors.status_bar_border = c(p::BORDER());

    colors.scrollbar = c(p::BORDER_SOFT());
    colors.scrollbar_thumb = c(p::THUMB_BG());
    colors.scrollbar_thumb_hover = c(p::OUTLINE());
    colors.overlay = try_parse_color("#1C263352").expect("遮罩颜色合法");
    colors.window_border = c(p::BORDER());

    colors.switch = c(p::ACCENT_COLOR());
    colors.switch_thumb = c(p::ON_PRIMARY());
    colors.skeleton = c(p::BORDER_SOFT());
    colors.slider_bar = c(p::BORDER_SOFT());
    colors.slider_thumb = c(p::ACCENT_COLOR());
    colors.chart_1 = c(p::ACCENT_COLOR());
    colors.chart_2 = c(p::TERTIARY_BAR());
    colors.chart_3 = c(p::GREEN_BAR());
    colors.chart_4 = c(p::WARN());
    colors.chart_5 = c(p::SELECT_BAR());
    colors.drag_border = c(p::ACCENT_COLOR());
    colors.drop_target = c(p::CYAN_BG());
    colors.description_list_label = c(p::SURFACE_LOW());
    colors.description_list_label_foreground = c(p::MUTED());
}

