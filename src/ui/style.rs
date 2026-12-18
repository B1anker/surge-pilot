use crate::surge::RuleType;
use gpui_kit::component::{
    Icon, IconName,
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
    pub shadow_color: Hsla,
    pub shadow_strong: Hsla,
    pub shadow_accent: Hsla,
}

impl Palette {
    pub fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            Self {
                is_dark: true,
                canvas: rgb(0x0b0f17).into(),
                sidebar: rgb(0x101622).into(),
                surface: rgb(0x151d2b).into(),
                surface_subtle: rgb(0x1a2334).into(),
                surface_hover: rgb(0x212d42).into(),
                surface_active: rgb(0x293750).into(),
                border: hsla(220.0 / 360.0, 0.35, 0.85, 0.08),
                border_strong: hsla(220.0 / 360.0, 0.35, 0.85, 0.16),
                fg: rgb(0xf1f5f9).into(),
                fg_secondary: rgb(0xcbd5e1).into(),
                fg_muted: rgb(0x94a3b8).into(),
                accent: rgb(0x5b8cff).into(),
                accent_end: rgb(0x818cf8).into(),
                accent_hover: rgb(0x4a7df8).into(),
                accent_fg: rgb(0xffffff).into(),
                accent_soft: hsla(224.0 / 360.0, 0.95, 0.68, 0.16),
                success: rgb(0x34d399).into(),
                warning: rgb(0xfbbf24).into(),
                danger: rgb(0xfb7185).into(),
                info: rgb(0x38bdf8).into(),
                violet: rgb(0xa78bfa).into(),
                teal: rgb(0x2dd4bf).into(),
                shadow_color: hsla(0.0, 0.0, 0.0, 0.40),
                shadow_strong: hsla(0.0, 0.0, 0.0, 0.60),
                shadow_accent: hsla(224.0 / 360.0, 0.95, 0.60, 0.35),
            }
        } else {
            Self {
                is_dark: false,
                canvas: rgb(0xf3f6fb).into(),
                sidebar: rgb(0xebeff7).into(),
                surface: rgb(0xffffff).into(),
                surface_subtle: rgb(0xf7f9fd).into(),
                surface_hover: rgb(0xf0f4fc).into(),
                surface_active: rgb(0xe5ecf9).into(),
                border: hsla(222.0 / 360.0, 0.25, 0.16, 0.085),
                border_strong: hsla(222.0 / 360.0, 0.25, 0.16, 0.16),
                fg: rgb(0x0f172a).into(),
                fg_secondary: rgb(0x475569).into(),
                fg_muted: rgb(0x64748b).into(),
                accent: rgb(0x3b6cf6).into(),
                accent_end: rgb(0x6366f1).into(),
                accent_hover: rgb(0x2c5ce6).into(),
                accent_fg: rgb(0xffffff).into(),
                accent_soft: hsla(224.0 / 360.0, 0.91, 0.60, 0.10),
                success: rgb(0x10b981).into(),
                warning: rgb(0xd97706).into(),
                danger: rgb(0xf43f5e).into(),
                info: rgb(0x0284c7).into(),
                violet: rgb(0x7c3aed).into(),
                teal: rgb(0x0d9488).into(),
                shadow_color: hsla(222.0 / 360.0, 0.45, 0.12, 0.06),
                shadow_strong: hsla(222.0 / 360.0, 0.45, 0.12, 0.14),
                shadow_accent: hsla(224.0 / 360.0, 0.90, 0.55, 0.30),
            }
        }
    }

    pub fn card_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_color,
                offset: point(px(0.), px(1.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: self.shadow_color,
                offset: point(px(0.), px(6.)),
                blur_radius: px(18.),
                spread_radius: px(-4.),
                inset: false,
            },
        ]
    }

    pub fn subtle_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.shadow_color,
            offset: point(px(0.), px(2.)),
            blur_radius: px(8.),
            spread_radius: px(-2.),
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
                blur_radius: px(6.),
                spread_radius: px(0.),
                inset: false,
            },
        ]
    }

    pub fn accent_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.shadow_accent,
            offset: point(px(0.), px(4.)),
            blur_radius: px(14.),
            spread_radius: px(-2.),
            inset: false,
        }]
    }

    pub fn primary_gradient(&self) -> Background {
        linear_gradient(
            135.0,
            linear_color_stop(self.accent, 0.0),
            linear_color_stop(self.accent_end, 1.0),
        )
    }

    pub fn primary_gradient_hover(&self) -> Background {
        linear_gradient(
            135.0,
            linear_color_stop(self.accent_hover, 0.0),
            linear_color_stop(self.accent, 1.0),
        )
    }

    pub fn composer_gradient(&self) -> Background {
        linear_gradient(
            135.0,
            linear_color_stop(
                self.accent.opacity(if self.is_dark { 0.14 } else { 0.06 }),
                0.0,
            ),
            linear_color_stop(
                self.violet.opacity(if self.is_dark { 0.10 } else { 0.04 }),
                1.0,
            ),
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
            return self.accent;
        }
        let palette = [self.teal, self.accent, self.violet, self.info, self.warning];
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
        theme.colors.sidebar_accent = p.surface;
        theme.colors.sidebar_accent_foreground = p.fg;
        theme.colors.sidebar_foreground = p.fg_secondary;
        theme.colors.success = p.success;
        theme.colors.warning = p.warning;
        theme.colors.danger = p.danger;
        theme.colors.info = p.info;
    });
}

/// Smooth view-switch entrance animation (fade + gentle upward glide).
pub fn animated_view(id: impl Into<ElementId>, content: Div) -> impl IntoElement {
    content.with_animation(
        id,
        Animation::new(Duration::from_millis(230)).with_easing(ease_out_quint()),
        |el, delta| {
            let t = delta.clamp(0.0, 1.0);
            el.opacity(0.2 + 0.8 * t).pt(px((1.0 - t) * 10.0))
        },
    )
}

/// Smooth drawer / inline panel entrance animation.
pub fn animated_panel(id: impl Into<ElementId>, content: Div) -> impl IntoElement {
    content.with_animation(
        id,
        Animation::new(Duration::from_millis(210)).with_easing(ease_out_quint()),
        |el, delta| {
            let t = delta.clamp(0.0, 1.0);
            el.opacity(0.15 + 0.85 * t).mt(px((1.0 - t) * 6.0))
        },
    )
}

/// Smooth toast pop-up entrance animation.
pub fn animated_toast<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    content: E,
) -> impl IntoElement {
    content.with_animation(
        id,
        Animation::new(Duration::from_millis(260)).with_easing(ease_out_quint()),
        |el, delta| {
            let t = delta.clamp(0.0, 1.0);
            el.opacity(t).mb(px((t - 1.0) * 14.0))
        },
    )
}

/// Live pulsing status indicator dot with a soft breathing halo.
pub fn breathing_dot(id: impl Into<ElementId>, dot_size: Pixels, color: Hsla) -> impl IntoElement {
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
                .bg(color.opacity(0.28))
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(2200))
                        .repeat_synced()
                        .with_easing(pulsating_between(0.22, 0.95)),
                    |el, delta| el.opacity(delta),
                ),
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
            Animation::new(Duration::from_millis(820)).repeat(),
            |el, delta| el.transform(Transformation::rotate(percentage(delta.clamp(0., 1.)))),
        )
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
            SpringAnimation::new(SpringConfig::new(360.0, 28.0, 1.0)).to(if expanded {
                0.5_f32
            } else {
                0.0_f32
            }),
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
        hsla(220.0 / 360.0, 0.25, 0.45, 0.32)
    } else {
        hsla(222.0 / 360.0, 0.20, 0.60, 0.32)
    };
    let track_hover = if checked {
        active_color.opacity(0.86)
    } else if p.is_dark {
        hsla(220.0 / 360.0, 0.25, 0.55, 0.44)
    } else {
        hsla(222.0 / 360.0, 0.22, 0.50, 0.44)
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
                    blur_radius: px(2.5),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .absolute()
                .top(px(2.))
                .with_spring(
                    thumb_id,
                    SpringAnimation::new(SpringConfig::new(420.0, 32.0, 1.0)).to(if checked {
                        px(15.)
                    } else {
                        px(2.)
                    }),
                    |el, left| el.left(left),
                ),
        )
}

/// Crisp card container with elevated surface, hairline border, and soft ambient shadow.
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
