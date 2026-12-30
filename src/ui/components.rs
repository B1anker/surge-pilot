//! Shared, domain-agnostic UI primitives built on `Palette` and `gpui-kit`.
//!
//! Centralizing modal shells, banners, and status pills eliminates duplicated
//! layout boilerplate across views and ensures visual consistency.

use gpui_kit::*;

use super::style::{Palette, card};

/// Full-window dimmed modal backdrop with scroll occlusion enabled.
/// Callers attach `.on_mouse_down(...)` to dismiss and `.child(modal)` for content.
pub fn modal_backdrop(id: impl Into<ElementId>, p: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .absolute()
        .inset_0()
        .bg(hsla(0.0, 0.0, 0.0, if p.is_dark { 0.56 } else { 0.28 }))
        .flex()
        .items_center()
        .justify_center()
        .p_6()
}

/// Elevated modal card container that stops backdrop click-through propagation.
pub fn modal_card(width: Pixels, p: Palette) -> Div {
    card(p)
        .w(width)
        .max_w_full()
        .p_4()
        .flex()
        .flex_col()
        .shadow(vec![BoxShadow {
            color: p.shadow_strong,
            offset: point(px(0.), px(12.)),
            blur_radius: px(32.),
            spread_radius: px(0.),
            inset: false,
        }])
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Compact rounded status pill badge.
pub fn status_pill(bg: Hsla, fg: Hsla, text: impl Into<SharedString>) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_md()
        .bg(bg)
        .text_size(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .flex_shrink_0()
        .child(text.into())
}

/// Inline feedback banner for success notes or error alerts inside modals/drawers.
pub fn notice_banner(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    is_error: bool,
    p: Palette,
) -> impl IntoElement {
    let base = div()
        .id(id)
        .test_support()
        .w_full()
        .px_3()
        .py_1p5()
        .rounded_lg()
        .text_xs()
        .whitespace_normal()
        .child(text.into());
    if is_error {
        base.bg(p.danger.opacity(0.11))
            .border_1()
            .border_color(p.danger.opacity(0.32))
            .text_color(p.danger)
    } else {
        base.bg(p.success.opacity(0.1)).text_color(p.success)
    }
}
