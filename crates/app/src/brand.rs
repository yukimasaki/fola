// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Flutto artwork embedded for the sidebar, release notes and About page.

use std::sync::{Arc, LazyLock};

use gpui::{
    AnyElement, Image, ImageFormat, InteractiveElement, IntoElement, ParentElement, Styled, div,
    img,
};

use crate::a11y::A11yExt as _;
use crate::theme;
use gpui::StatefulInteractiveElement;

static SMALL: LazyLock<Arc<Image>> =
    LazyLock::new(|| png(include_bytes!("../assets/brand/flutto/i32.png")));
static LARGE: LazyLock<Arc<Image>> =
    LazyLock::new(|| png(include_bytes!("../assets/brand/flutto/i96.png")));

fn png(bytes: &'static [u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}

/// Sidebar mark: 16 px, centered on the sidebar's icon column (the Home row and the tree icons
/// below it), with a little more room before the back button than between the nav buttons.
pub(crate) fn sidebar_mark() -> impl IntoElement {
    div()
        .flex_none()
        .ml(theme::s_4())
        .mr(theme::s_8())
        .child(img(SMALL.clone()).size(theme::icon()))
}

// S2 with the T15 wordmark at 94% wave height. Load only the active theme on demand.
static LOGO: LazyLock<Arc<Image>> =
    LazyLock::new(|| png(include_bytes!("../assets/brand/flutto/logo.png")));
static LOGO_DARK: LazyLock<Arc<Image>> =
    LazyLock::new(|| png(include_bytes!("../assets/brand/flutto/logo-dark.png")));

pub(crate) fn logo() -> impl IntoElement {
    scaled_logo(1.)
}

pub(crate) fn scaled_logo(factor: f32) -> impl IntoElement {
    let artwork = if theme::is_dark() { &LOGO_DARK } else { &LOGO };
    div()
        .id("flutto-logo")
        .a11y(gpui::Role::Heading, arke_core::identity::PRODUCT_NAME)
        .aria_level(1)
        .flex()
        .items_center()
        .h(theme::scaled_px(62. * factor))
        .child(
            img(Arc::clone(artwork))
                .w(theme::scaled_px(202.2 * factor))
                .h(theme::scaled_px(48. * factor)),
        )
}

pub(crate) fn about_mark() -> AnyElement {
    img(LARGE.clone())
        .size(crate::theme::scaled_px(62.))
        .flex_none()
        .into_any_element()
}
