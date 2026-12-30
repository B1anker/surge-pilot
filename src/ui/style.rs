use crate::surge::RuleType;
use gpui_kit::component::{
    Icon, IconName, h_flex,
    theme::{Theme, ThemeMode},
};
use gpui_kit::*;
use std::time::Duration;

#[derive(Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub canvas: Hsla,
    pub sidebar: Hsla,
    pub surface: Hsla,
    pub surface_subtle: Hsla,
    pub surface_hover: Hsla,
    pub surface_active: Hsla,
    pub row_selected: Hsla,
    pub row_selected_border: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub fg: Hsla,
    pub fg_secondary: Hsla,
    pub fg_muted: Hsla,
    pub accent: Hsla,
    pub accent_end: Hsla,
    pub accent_hover: Hsla,
    pub accent_fg: Hsla,
    pub accent_soft: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub info: Hsla,
    pub violet: Hsla,
    pub teal: Hsla,
    pub floating_bg: Hsla,
    pub floating_border: Hsla,
    pub shadow_color: Hsla,
    pub shadow_strong: Hsla,
    pub shadow_accent: Hsla,
}

impl Palette {
    pub fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            // Linear / Raycast inspired obsidian engineering dark theme (Design 2)
            Self {
                is_dark: true,
                canvas: rgb(0x0d0f14).into(),
                sidebar: rgb(0x11131a).into(),
                surface: rgb(0x141720).into(),
                surface_subtle: rgb(0x1b1f2b).into(),
                surface_hover: rgb(0x212636).into(),
                surface_active: rgb(0x282f42).into(),
                row_selected: hsla(238.0 / 360.0, 0.85, 0.67, 0.14),
                row_selected_border: hsla(238.0 / 360.0, 0.85, 0.67, 0.42),
                border: hsla(220.0 / 360.0, 0.25, 0.90, 0.08),
                border_strong: hsla(220.0 / 360.0, 0.25, 0.90, 0.15),
                fg: rgb(0xf3f4f6).into(),
                fg_secondary: rgb(0xc4cad8).into(),
                fg_muted: rgb(0x7d859a).into(),
                accent: rgb(0x6e72f7).into(),
                accent_end: rgb(0x8488ff).into(),
                accent_hover: rgb(0x5e62ec).into(),
                accent_fg: rgb(0xffffff).into(),
                accent_soft: hsla(238.0 / 360.0, 0.89, 0.70, 0.18),
                success: rgb(0x34d399).into(),
                warning: rgb(0xf59e0b).into(),
                danger: rgb(0xf87171).into(),
                info: rgb(0x38bdf8).into(),
                violet: rgb(0xa78bfa).into(),
                teal: rgb(0x2dd4bf).into(),
                floating_bg: rgb(0x191d29).into(),
                floating_border: hsla(238.0 / 360.0, 0.65, 0.75, 0.25),
                shadow_color: hsla(0.0, 0.0, 0.0, 0.45),
                shadow_strong: hsla(0.0, 0.0, 0.0, 0.68),
                shadow_accent: hsla(238.0 / 360.0, 0.89, 0.62, 0.36),
            }
        } else {
            // Native macOS Tahoe / Sequoia light theme (Designs 1 & 3)
            Self {
                is_dark: false,
                canvas: rgb(0xf7f8fa).into(),
                sidebar: rgb(0xf1f3f6).into(),
                surface: rgb(0xffffff).into(),
                surface_subtle: rgb(0xf4f5f7).into(),
                surface_hover: rgb(0xf2f5fa).into(),
                surface_active: rgb(0xe7effd).into(),
                row_selected: hsla(212.0 / 360.0, 1.0, 0.52, 0.095),
                row_selected_border: hsla(212.0 / 360.0, 1.0, 0.52, 0.36),
                border: hsla(220.0 / 360.0, 0.14, 0.14, 0.08),
                border_strong: hsla(220.0 / 360.0, 0.14, 0.14, 0.15),
                fg: rgb(0x111827).into(),
                fg_secondary: rgb(0x4b5563).into(),
                fg_muted: rgb(0x6b7280).into(),
                accent: rgb(0x0a7aff).into(),
                accent_end: rgb(0x2b8bff).into(),
                accent_hover: rgb(0x0066dc).into(),
                accent_fg: rgb(0xffffff).into(),
                accent_soft: hsla(212.0 / 360.0, 1.0, 0.52, 0.11),
                success: rgb(0x16a34a).into(),
                warning: rgb(0xd97706).into(),
                danger: rgb(0xdc2626).into(),
                info: rgb(0x0284c7).into(),
                violet: rgb(0x7c3aed).into(),
                teal: rgb(0x0d9488).into(),
                floating_bg: rgb(0xffffff).into(),
                floating_border: hsla(220.0 / 360.0, 0.16, 0.14, 0.13),
                shadow_color: hsla(220.0 / 360.0, 0.35, 0.10, 0.06),
                shadow_strong: hsla(220.0 / 360.0, 0.35, 0.10, 0.15),
                shadow_accent: hsla(212.0 / 360.0, 0.95, 0.50, 0.28),
            }
        }
    }

    pub fn card_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.shadow_color,
            offset: point(px(0.), px(1.)),
            blur_radius: px(3.),
            spread_radius: px(0.),
            inset: false,
        }]
    }

    pub fn floating_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_strong,
                offset: point(px(0.), px(12.)),
                blur_radius: px(32.),
                spread_radius: px(-6.),
                inset: false,
            },
            BoxShadow {
                color: self.shadow_color,
                offset: point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
                inset: false,
            },
        ]
    }

    pub fn accent_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.shadow_accent,
            offset: point(px(0.), px(2.)),
            blur_radius: px(10.),
            spread_radius: px(-2.),
            inset: false,
        }]
    }

    pub fn primary_bg(&self) -> Background {
        linear_gradient(
            180.0,
            linear_color_stop(self.accent_end, 0.0),
            linear_color_stop(self.accent, 1.0),
        )
    }

    pub fn primary_bg_hover(&self) -> Background {
        linear_gradient(
            180.0,
            linear_color_stop(self.accent, 0.0),
            linear_color_stop(self.accent_hover, 1.0),
        )
    }

    pub fn group_color(&self, group_id: &str) -> Hsla {
        let lower = group_id.to_lowercase();
        if lower == "direct" || lower.contains("直连") || lower.contains("国内") {
            return self.success;
        }
        if lower == "reject"
            || lower.contains("ad")
            || lower.contains("拦截")
            || lower.contains("广告")
        {
            return self.danger;
        }
        if lower == "ai"
            || lower.contains("claude")
            || lower.contains("gpt")
            || lower.contains("openai")
            || lower.contains("gemini")
        {
            return self.violet;
        }
        if lower.contains("dns") {
            return self.info;
        }
        if lower == "proxy" || lower.contains("代理") {
            return if self.is_dark {
                self.accent
            } else {
                self.warning
            };
        }
        let palette = [self.info, self.teal, self.warning, self.violet, self.accent];
        let hash = group_id.bytes().fold(0usize, |acc, b| {
            acc.wrapping_mul(31).wrapping_add(b as usize)
        });
        palette[hash % palette.len()]
    }

    pub fn rule_type_color(&self, rt: RuleType) -> Hsla {
        match rt {
            RuleType::DomainSuffix => self.accent,
            RuleType::Domain => self.info,
            RuleType::DomainKeyword => self.warning,
            RuleType::ProcessName => self.violet,
        }
    }
}

pub fn sync_component_theme(is_dark: bool, window: Option<&mut Window>, cx: &mut App) {
    let mode = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, window, cx);
    let p = Palette::for_mode(is_dark);
    Theme::update(cx, |theme| {
        theme.colors.primary = p.accent;
        theme.colors.primary_hover = p.accent_hover;
        theme.colors.primary_foreground = p.accent_fg;
        theme.colors.ring = p.accent;
        theme.colors.caret = p.accent;
        theme.colors.background = p.surface;
        theme.colors.foreground = p.fg;
        theme.colors.muted_foreground = p.fg_muted;
        theme.colors.border = p.border_strong;
        theme.colors.input = p.border_strong;
        theme.colors.secondary = p.surface_subtle;
        theme.colors.secondary_hover = p.surface_hover;
        theme.colors.sidebar = p.sidebar;
        theme.colors.sidebar_border = p.border;
        theme.colors.sidebar_accent = p.surface_active;
        theme.colors.sidebar_accent_foreground = p.fg;
        theme.colors.sidebar_foreground = p.fg_secondary;
        theme.colors.success = p.success;
        theme.colors.warning = p.warning;
        theme.colors.danger = p.danger;
        theme.colors.info = p.info;
        theme.colors.popover = p.floating_bg;
        theme.colors.popover_foreground = p.fg;
        theme.colors.chart_1 = p.accent;
        theme.colors.chart_2 = p.success;
        theme.colors.chart_3 = p.violet;
        theme.colors.chart_4 = p.info;
        theme.colors.chart_5 = p.warning;
        theme.colors.chart_grid = p.border_strong;
        theme.colors.slider_bar = p.accent;
        theme.colors.slider_thumb = rgb(0xffffff).into();
    });
}

/// Smooth view-switch entrance animation (pure GPU opacity — zero layout reflow).
pub fn animated_view(id: impl Into<ElementId>, content: Div) -> impl IntoElement {
    content.with_animation(
        id,
        Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
        |el, delta| {
            let t = delta.clamp(0.0, 1.0);
            el.opacity(0.45 + 0.55 * t)
        },
    )
}

/// Smooth inspector inner content transition when switching selected rule or mode
/// (pure GPU opacity — avoids horizontal layout reflow inside fixed-width drawers).
pub fn animated_inspector_content(id: impl Into<ElementId>, content: Div) -> impl IntoElement {
    content.with_animation(
        id,
        Animation::new(Duration::from_millis(150)).with_easing(ease_out_quint()),
        |el, delta| {
            let t = delta.clamp(0.0, 1.0);
            el.opacity(0.45 + 0.55 * t)
        },
    )
}

/// Smooth drawer / inline panel entrance animation.
pub fn animated_panel(id: impl Into<ElementId>, content: Div) -> impl IntoElement {
    content.with_animation(
        id,
        Animation::new(Duration::from_millis(200)).with_easing(ease_out_quint()),
        |el, delta| {
            let t = delta.clamp(0.0, 1.0);
            el.opacity(0.2 + 0.8 * t).mt(px((1.0 - t) * 6.0))
        },
    )
}

/// Smooth floating pill entrance from bottom.
pub fn animated_floating_bar<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    content: E,
) -> impl IntoElement {
    content.with_animation(
        id,
        Animation::new(Duration::from_millis(240)).with_easing(ease_out_quint()),
        |el, delta| {
            let t = delta.clamp(0.0, 1.0);
            el.opacity(t).mb(px((t - 1.0) * 14.0))
        },
    )
}

/// Smooth top-center toast drop-in entrance.
pub fn animated_toast<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    content: E,
) -> impl IntoElement {
    content.with_animation(
        id,
        Animation::new(Duration::from_millis(240)).with_easing(ease_out_quint()),
        |el, delta| {
            let t = delta.clamp(0.0, 1.0);
            el.opacity(t).mt(px((1.0 - t) * -14.0))
        },
    )
}

/// Crisp live status indicator dot with a soft static halo (zero idle redraw overhead).
pub fn breathing_dot(_id: impl Into<ElementId>, dot_size: Pixels, color: Hsla) -> impl IntoElement {
    let halo_size = dot_size + px(6.);
    div()
        .w(halo_size)
        .h(halo_size)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .relative()
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_full()
                .bg(color.opacity(0.24)),
        )
        .child(div().w(dot_size).h(dot_size).rounded_full().bg(color))
}

/// Smooth rotating loading icon.
pub fn spinning_icon(id: impl Into<ElementId>, size: Pixels, color: Hsla) -> impl IntoElement {
    Icon::new(IconName::LoaderCircle)
        .size(size)
        .text_color(color)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(800)).repeat(),
            |el, delta| el.transform(Transformation::rotate(percentage(delta.clamp(0., 1.)))),
        )
}

/// Crisp circular progress ring painted with GPUI `PathBuilder::stroke`.
/// Draws a full circular track and a clockwise progress arc starting at 12 o'clock.
pub fn progress_circle(
    size: Pixels,
    stroke: Pixels,
    fraction: f32,
    track: Hsla,
    fill: Hsla,
) -> AnyElement {
    let clamped = fraction.clamp(0.0, 1.0);
    canvas(
        move |_bounds, _window, _cx| {},
        move |bounds, _, window, _cx| {
            let cx_f = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy_f = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let stroke_f = f32::from(stroke).max(1.0);
            let r = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5
                - stroke_f * 0.5)
                .max(1.0);
            let steps = 48usize;
            let start = -std::f32::consts::FRAC_PI_2;

            let mut track_pb = PathBuilder::stroke(stroke);
            for i in 0..=steps {
                let angle = start + (i as f32 / steps as f32) * std::f32::consts::TAU;
                let pt = point(px(cx_f + r * angle.cos()), px(cy_f + r * angle.sin()));
                if i == 0 {
                    track_pb.move_to(pt);
                } else {
                    track_pb.line_to(pt);
                }
            }
            if let Ok(path) = track_pb.build() {
                window.paint_path(path, track);
            }

            if clamped > 0.002 {
                let arc_steps = ((steps as f32 * clamped).ceil() as usize).max(2);
                let sweep = clamped * std::f32::consts::TAU;
                let mut fill_pb = PathBuilder::stroke(stroke);
                for i in 0..=arc_steps {
                    let angle = start + (i as f32 / arc_steps as f32) * sweep;
                    let pt = point(px(cx_f + r * angle.cos()), px(cy_f + r * angle.sin()));
                    if i == 0 {
                        fill_pb.move_to(pt);
                    } else {
                        fill_pb.line_to(pt);
                    }
                }
                if let Ok(path) = fill_pb.build() {
                    window.paint_path(path, fill);
                }
            }
        },
    )
    .w(size)
    .h(size)
    .flex_shrink_0()
    .into_any_element()
}

/// Rotating chevron with physical spring physics.
pub fn spring_chevron(
    id: impl Into<ElementId>,
    expanded: bool,
    size: Pixels,
    color: Hsla,
) -> impl IntoElement {
    Icon::new(IconName::ChevronDown)
        .size(size)
        .text_color(color)
        .with_spring(
            id,
            SpringAnimation::new(SpringConfig::new(360.0, 28.0, 1.0))
                .with_epsilon(0.005)
                .to(if expanded { 0.5_f32 } else { 0.0_f32 }),
            |el, turns| el.transform(Transformation::rotate(percentage(turns.clamp(0., 1.)))),
        )
}

/// Directional disclosure arrow (`ChevronRight`) that smoothly spring-rotates
/// 90 degrees clockwise from right (collapsed) to down (expanded).
pub fn spring_disclosure_arrow(
    id: impl Into<ElementId>,
    expanded: bool,
    size: Pixels,
    color: Hsla,
) -> impl IntoElement {
    Icon::new(IconName::ChevronRight)
        .size(size)
        .text_color(color)
        .with_spring(
            id,
            SpringAnimation::new(SpringConfig::new(400.0, 30.0, 1.0))
                .with_epsilon(0.004)
                .to(if expanded { 0.25_f32 } else { 0.0_f32 }),
            |el, turns| el.transform(Transformation::rotate(percentage(turns.clamp(0., 1.)))),
        )
}

/// Tactile macOS-style toggle switch with physical spring thumb travel.
pub fn spring_toggle_switch(
    id: impl Into<ElementId>,
    checked: bool,
    active_color: Hsla,
    p: Palette,
) -> Stateful<Div> {
    let id = id.into();
    let track_bg = if checked {
        active_color
    } else if p.is_dark {
        hsla(220.0 / 360.0, 0.22, 0.42, 0.34)
    } else {
        hsla(220.0 / 360.0, 0.14, 0.62, 0.36)
    };
    let track_hover = if checked {
        active_color.opacity(0.86)
    } else if p.is_dark {
        hsla(220.0 / 360.0, 0.22, 0.52, 0.46)
    } else {
        hsla(220.0 / 360.0, 0.14, 0.52, 0.48)
    };
    let thumb_id = ElementId::Name(SharedString::from(format!("{id}-thumb")));

    div()
        .id(id)
        .w(px(30.))
        .h(px(17.))
        .rounded_full()
        .bg(track_bg)
        .relative()
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |s| s.bg(track_hover))
        .child(
            div()
                .w(px(13.))
                .h(px(13.))
                .rounded_full()
                .bg(rgb(0xffffff))
                .shadow(vec![BoxShadow {
                    color: hsla(0.0, 0.0, 0.0, 0.22),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(2.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .absolute()
                .top(px(2.))
                .with_spring(
                    thumb_id,
                    SpringAnimation::new(SpringConfig::new(420.0, 32.0, 1.0))
                        .with_epsilon(0.35)
                        .to(if checked { px(15.) } else { px(2.) }),
                    |el, left| el.left(left),
                ),
        )
}

/// Crisp hairline-bordered container used in secondary views.
pub fn card(p: Palette) -> Div {
    div()
        .w_full()
        .flex_shrink_0()
        .rounded_xl()
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .shadow(p.card_shadows())
}

/// Small colored dot for semantic policy group indicators.
pub fn color_dot(color: Hsla, size: Pixels) -> Div {
    div()
        .w(size)
        .h(size)
        .rounded_full()
        .flex_shrink_0()
        .bg(color)
}

/// Crisp keyboard shortcut keycap pill (e.g. `⌘K`, `⌘1`, `⌘S`).
pub fn kbd_badge(text: &'static str, p: Palette) -> Div {
    div()
        .px_1p5()
        .py(px(1.))
        .rounded(px(5.))
        .bg(if p.is_dark {
            hsla(220.0 / 360.0, 0.25, 0.85, 0.08)
        } else {
            hsla(220.0 / 360.0, 0.14, 0.14, 0.06)
        })
        .border_1()
        .border_color(p.border)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.fg_muted)
        .flex_shrink_0()
        .child(text)
}

/// Monospace compact Surge rule-type badge (e.g., `DOMAIN-SUFFIX`, `PROCESS-NAME`).
pub fn rule_type_tag(rt: RuleType, mono: SharedString, p: Palette) -> Div {
    let label = match rt {
        RuleType::DomainSuffix => "DOMAIN-SUFFIX",
        RuleType::Domain => "DOMAIN",
        RuleType::DomainKeyword => "KEYWORD",
        RuleType::ProcessName => "PROCESS-NAME",
    };
    div()
        .px_1p5()
        .py(px(2.))
        .rounded(px(5.))
        .bg(p.surface_subtle)
        .border_1()
        .border_color(p.border)
        .font_family(mono)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.fg_secondary)
        .flex_shrink_0()
        .child(label)
}

/// Dot-prefixed semantic policy badge (Designs 1, 2 & 3 fusion).
pub fn policy_badge(label: String, color: Hsla, p: Palette) -> Div {
    h_flex()
        .px_2()
        .py(px(2.5))
        .rounded_full()
        .bg(color.opacity(if p.is_dark { 0.16 } else { 0.10 }))
        .border_1()
        .border_color(color.opacity(if p.is_dark { 0.30 } else { 0.24 }))
        .items_center()
        .gap_1p5()
        .flex_shrink_0()
        .child(color_dot(color, px(6.)))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .truncate()
                .child(label),
        )
}
