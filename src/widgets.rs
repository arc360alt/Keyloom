//! Material Design 2 building blocks: buttons, chips, cards, tabs, list rows, progress, dialogs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, ElementId, FontWeight, Hsla, MouseButton, ParentElement, Pixels,
    Point, Rgba, SharedString, Stateful, Styled, Svg, Window, canvas, div, fill, point, prelude::*, px, size, svg,
};

use crate::assets::icon_path;
use crate::theme;

// ---------------------------------------------------------------------------------------------------
// Material ink ripple: pressing an element starts a circle at the pointer that grows to cover it and fades.

const RIPPLE_SECS: f32 = 0.45;

thread_local! {
    /// element key -> (where it was pressed, when)
    static RIPPLES: RefCell<HashMap<String, (Point<Pixels>, Instant)>> = RefCell::new(HashMap::new());
}

/// Give `el` a ripple in `color` (its alpha is the ripple's peak opacity). `centered` ripples grow from the
/// middle, like Material icon buttons. Call it last, so the ripple paints over the element's content.
pub fn with_ripple(el: Stateful<Div>, key: impl std::fmt::Debug, color: Hsla, centered: bool) -> Stateful<Div> {
    let key = format!("{key:?}");
    let down = key.clone();
    el.relative()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, move |e, window, _| {
            RIPPLES.with(|r| r.borrow_mut().insert(down.clone(), (e.position, Instant::now())));
            window.refresh();
        })
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let Some((at, t0)) = RIPPLES.with(|r| r.borrow().get(&key).copied()) else { return };
                    let p = t0.elapsed().as_secs_f32() / RIPPLE_SECS;
                    if p >= 1. {
                        RIPPLES.with(|r| r.borrow_mut().remove(&key));
                        return;
                    }
                    let center = if centered || !bounds.contains(&at) { bounds.center() } else { at };
                    // reach the farthest corner
                    let far = [bounds.origin, bounds.top_right(), bounds.bottom_left(), bounds.bottom_right()]
                        .iter()
                        .map(|c| {
                            let (dx, dy) = (f32::from(c.x - center.x), f32::from(c.y - center.y));
                            (dx * dx + dy * dy).sqrt()
                        })
                        .fold(0f32, f32::max);
                    let max_r = if centered { f32::from(bounds.size.width.min(bounds.size.height)) / 2. } else { far };
                    let grow = 1. - (1. - (p / 0.7).min(1.)).powi(3); // ease out, done at 70 %
                    let r = max_r * (0.15 + 0.85 * grow);
                    let alpha = color.a * if p < 0.5 { 1. } else { 1. - (p - 0.5) / 0.5 };
                    let quad = fill(
                        Bounds::new(point(center.x - px(r), center.y - px(r)), size(px(2. * r), px(2. * r))),
                        color.opacity(alpha),
                    )
                    .corner_radii(px(r));
                    window.paint_quad(quad);
                    window.request_animation_frame();
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
}

pub type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub fn icon(name: &str, size: f32, color: impl Into<Hsla>) -> Svg {
    svg().path(icon_path(name)).size(px(size)).flex_none().text_color(color.into())
}

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Contained,
    Outlined,
    Text,
    Danger,
    Secondary,
}

/// A Material button: 36 px high, uppercase medium label, 4 px corners.
pub fn button(
    id: impl Into<ElementId>,
    label: &str,
    kind: Btn,
    icon_name: Option<&str>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, fg, border): (Option<Rgba>, Rgba, Option<Rgba>) = match kind {
        Btn::Contained => (Some(theme::primary()), theme::on_primary(), None),
        Btn::Secondary => (Some(theme::secondary()), theme::on_primary(), None),
        Btn::Danger => (Some(theme::error()), theme::on_primary(), None),
        Btn::Outlined => (None, theme::primary(), Some(theme::divider())),
        Btn::Text => (None, theme::primary(), None),
    };
    let (bg, fg) = if enabled {
        (bg, fg)
    } else {
        (bg.map(|_| gpui::rgba(0xffffff1f)), theme::text_disabled())
    };
    let id: ElementId = id.into();
    let mut b = div()
        .id(id.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(36.))
        .px(px(if kind == Btn::Text { 8. } else { 16. }))
        .rounded(px(4.))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .whitespace_nowrap();
    if let Some(bg) = bg {
        b = b.bg(bg);
        if enabled {
            b = b.shadow_sm();
        }
    }
    if let Some(border) = border {
        b = b.border_1().border_color(border);
    }
    if let Some(name) = icon_name {
        b = b.child(icon(name, 18., fg));
    }
    b = b.child(label.to_uppercase());
    if enabled {
        let ink: Hsla = if bg.is_some() { gpui::rgba(0xffffff52).into() } else { theme::primary_alpha(0x4d).into() };
        b = with_ripple(b, id, ink, false);
        b = b
            .cursor_pointer()
            .hover(move |s| match bg {
                Some(_) => s.opacity(0.92).shadow_md(),
                None => s.bg(gpui::rgba(0xbb86fc14)),
            })
            .active(|s| s.opacity(0.8))
            .on_click(on_click);
    }
    b
}

pub fn icon_button(
    id: impl Into<ElementId>,
    name: &str,
    color: impl Into<Hsla>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: ElementId = id.into();
    let color: Hsla = color.into();
    let el = div()
        .id(id.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(40.))
        .rounded_full()
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover_overlay()))
        .active(|s| s.bg(theme::pressed_overlay()))
        .child(icon(name, 22., color))
        .on_click(on_click);
    with_ripple(el, id, color.opacity(0.3), true)
}

/// Filter / choice chip.
pub fn chip(
    id: impl Into<ElementId>,
    label: &str,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: ElementId = id.into();
    let el = div()
        .id(id.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(16.))
        .text_size(px(13.))
        .whitespace_nowrap()
        .cursor_pointer()
        .when(selected, |d| {
            d.bg(theme::selected_overlay())
                .text_color(theme::primary())
                .border_1()
                .border_color(theme::primary_alpha(0x80))
                .child(icon("check", 16., theme::primary()))
        })
        .when(!selected, |d| {
            d.bg(gpui::rgba(0xffffff14))
                .text_color(theme::text_high())
                .border_1()
                .border_color(gpui::rgba(0x00000000))
                .hover(|s| s.bg(gpui::rgba(0xffffff24)))
        })
        .child(label.to_string())
        .on_click(on_click);
    let ink: Hsla = if selected { theme::primary_alpha(0x4d).into() } else { gpui::rgba(0xffffff3d).into() };
    with_ripple(el, id, ink, false)
}

/// Material switch: a track with a thumb that slides right when on.
pub fn switch(
    id: impl Into<ElementId>,
    on: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: ElementId = id.into();
    let el = div()
        .id(id.clone())
        .relative()
        .flex_none()
        .w(px(40.))
        .h(px(24.))
        .when(enabled, |d| d.cursor_pointer().on_click(on_click))
        .when(!enabled, |d| d.opacity(0.38))
        .child(
            div()
                .absolute()
                .top(px(5.))
                .left(px(3.))
                .w(px(34.))
                .h(px(14.))
                .rounded(px(7.))
                .bg(if on { theme::primary_alpha(0x80) } else { gpui::rgba(0xffffff4d) }),
        )
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(if on { 20. } else { 0. }))
                .size(px(20.))
                .rounded_full()
                .shadow_sm()
                .bg(if on { theme::primary() } else { gpui::rgb(0xbdbdbd) }),
        );
    with_ripple(el, id, theme::primary_alpha(0x4d).into(), true)
}

/// A small, non-interactive status badge.
pub fn badge(label: impl Into<SharedString>, color: Rgba) -> Div {
    let c: Hsla = color.into();
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(24.))
        .px(px(10.))
        .rounded(px(12.))
        .bg(c.opacity(0.16))
        .text_color(c)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(label.into())
}

pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .bg(theme::surface1())
        .rounded(px(4.))
        .shadow_md()
        .overflow_hidden()
}

pub fn card_header(title: &str, subtitle: Option<String>) -> Div {
    div()
        .flex()
        .flex_col()
        .px(px(16.))
        .pt(px(16.))
        .pb(px(8.))
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::text_high())
                .child(title.to_string()),
        )
        .when_some(subtitle, |d, s| {
            d.child(div().pt(px(2.)).text_size(px(13.)).text_color(theme::text_medium()).child(s))
        })
}

pub fn overline(text: &str) -> Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text_medium())
        .child(text.to_uppercase())
}

pub fn body(text: impl Into<SharedString>) -> Div {
    div().text_size(px(14.)).line_height(px(20.)).text_color(theme::text_medium()).child(text.into())
}

pub fn divider() -> Div {
    div().h(px(1.)).w_full().flex_none().bg(theme::divider())
}

pub fn tab(
    id: impl Into<ElementId>,
    icon_name: &str,
    label: &str,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let color = if active { theme::primary() } else { theme::text_medium() };
    let id: ElementId = id.into();
    let el = div()
        .id(id.clone())
        .flex()
        .flex_col()
        .items_center()
        .justify_end()
        .h(px(48.))
        .min_w(px(110.))
        .px(px(16.))
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover_overlay()))
        .child(
            div()
                .flex()
                .flex_1()
                .items_center()
                .gap(px(8.))
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(icon(icon_name, 18., color))
                .child(label.to_uppercase()),
        )
        .child(div().h(px(2.)).w_full().when(active, |d| d.bg(theme::primary())))
        .on_click(on_click);
    with_ripple(el, id, theme::primary_alpha(0x3d).into(), false)
}

/// Determinate (Some(fraction)) or indeterminate (None) linear progress indicator.
pub fn linear_progress(fraction: Option<f32>, phase: f32) -> Div {
    let track = div().relative().h(px(4.)).w_full().bg(theme::primary_alpha(0x3d)).overflow_hidden();
    match fraction {
        Some(f) => track.child(
            div().absolute().top_0().left_0().h_full().w(gpui::relative(f.clamp(0.0, 1.0))).bg(theme::primary()),
        ),
        None => {
            let start = (phase.fract() * 1.4) - 0.4;
            track.child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(gpui::relative(start.max(0.0)))
                    .w(gpui::relative((0.4 + start.min(0.0)).max(0.0).min(1.0 - start.max(0.0))))
                    .bg(theme::primary()),
            )
        }
    }
}

/// Modal dialog on a scrim. `actions` are buttons laid out right-aligned.
pub fn dialog(title: &str, content: AnyElement, actions: Vec<AnyElement>) -> Stateful<Div> {
    div()
        .id("dialog-scrim")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::scrim())
        .occlude()
        .child(
            div()
                .id("dialog")
                .flex()
                .flex_col()
                .w(px(480.))
                .max_w_full()
                .bg(theme::surface24())
                .rounded(px(4.))
                .shadow_2xl()
                .child(
                    div()
                        .px(px(24.))
                        .pt(px(20.))
                        .pb(px(12.))
                        .text_size(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::text_high())
                        .child(title.to_string()),
                )
                .child(div().px(px(24.)).pb(px(20.)).child(content))
                .child(div().flex().justify_end().gap(px(8.)).p(px(8.)).children(actions)),
        )
}

/// List row (48 px+) with hover state; `selected` tints it with the primary color.
pub fn list_row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    let id: ElementId = id.into();
    let row = div()
        .id(id.clone())
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(44.))
        .px(px(16.))
        .py(px(4.))
        .cursor_pointer()
        .when(selected, |d| d.bg(theme::selected_overlay()))
        .when(!selected, |d| d.hover(|s| s.bg(theme::hover_overlay())));
    with_ripple(row, id, theme::primary_alpha(0x33).into(), false)
}

pub fn snackbar(text: &str) -> Div {
    div()
        .absolute()
        .bottom(px(24.))
        .left(px(24.))
        .max_w(px(560.))
        .flex()
        .items_center()
        .min_h(px(48.))
        .px(px(16.))
        .py(px(8.))
        .rounded(px(4.))
        .bg(gpui::rgb(0xe0e0e0))
        .text_color(gpui::rgba(0x000000de))
        .text_size(px(14.))
        .shadow_lg()
        .child(text.to_string())
}
