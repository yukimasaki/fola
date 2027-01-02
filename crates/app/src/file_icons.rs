// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Icons in full color on screen: the pictures of file types ([`crate::file_art`]) and of places
//! ([`arke_ui::place_art`]), drawn once for each look and size and kept.
//!
//! They are drawn at exactly the pixels they take on the display (GPUI's own SVG images are drawn
//! bigger and shrunk), so the small form's edges stay on whole pixels at 100%. Drawing one takes
//! a fraction of a millisecond and a screen of files needs only a few, so it is done when first
//! shown, as GPUI does for every other icon.

use std::collections::HashMap;
use std::sync::Arc;

use arke_core::Entry;
use arke_core::file_look::Look;
use arke_core::thumbs::Thumbnail;
use arke_ui::place_art;
use gpui::{
    AnyElement, App, Global, Pixels, RenderImage, SvgRenderer, SvgSize, Window, img, prelude::*,
    size,
};

mod flutto;
use crate::assets::Icon;
use crate::theme;

/// Icons drawn up to this size (at 100% interface scale) take the small form.
const SMALL_UP_TO: f32 = 24.;
/// Drawn icons kept; past it (sizing the icons view with the slider makes many) they are drawn
/// again as needed.
const KEPT: usize = 256;

/// What an icon shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Picture {
    /// A type of file, in its small or its large form.
    File { look: Look, small: bool, flutto: bool },
    /// A place, in the dark theme's colors or the light one's.
    Place { icon: Icon, dark: bool },
    Tile { icon: Icon, muted: bool },
    Frosted { icon: Icon, color: bool, outline: bool },
}

impl Picture {
    fn svg(self) -> Option<String> {
        match self {
            Self::File { look, small, flutto } => Some(if flutto {
                flutto::svg(&look, small)
            } else {
                crate::file_art::svg(&look, small)
            }),
            Self::Tile { icon, muted } => {
                let svg = tile_svg(icon)?;
                if !muted {
                    return Some(svg.to_owned());
                }
                // Keep the tile silhouettes identical at both sizes. Tune only the ink stops.
                let (top, bottom) = match icon {
                    Icon::KfDesktop => ("#82b8d5", "#32668b"),
                    Icon::KfDownload => ("#74b976", "#23734e"),
                    Icon::KfDocuments => ("#83b4e5", "#3c6aa3"),
                    Icon::KfPictures => ("#d19dce", "#79558b"),
                    Icon::KfMusic => ("#67bcb0", "#226e6e"),
                    Icon::KfVideos => ("#ee9b82", "#bc5552"),
                    Icon::Folder => ("#f5cc64", "#d78c20"),
                    _ => return None,
                };
                let mut stops = svg.split("stop-color=\"").skip(1)
                    .filter_map(|stop| stop.split_once('"').map(|(color, _)| color));
                Some(svg.replace(stops.next()?, top).replace(stops.next()?, bottom))
            }
            Self::Frosted { icon, color, outline } => frosted_svg(icon).map(|source| {
                let svg = if color {
                    source.replace("#85bdef", "#49a3ff").replace("#356a9f", "#174bbd")
                        .replace("#f9cb53", "#ffdc45").replace("#db8e19", "#f48200")
                        .replace("#50a69e", "#17d0ae").replace("#226765", "#007950")
                        .replace("#8ec4ec", "#b18ef8").replace("#3974ab", "#693aca")
                        .replace("#90c8ed", "#65d2ff").replace("#4c88ba", "#0472d2")
                } else { source.to_owned() };
                if !outline {
                    return svg;
                }
                match icon {
                    Icon::Sidebar => svg.replace("#41627e", "#173650").replace("#426685", "#173650"),
                    Icon::Workspaces => svg.replace("#305d87", "#173650").replace("#426789", "#203f60"),
                    Icon::TabsSide | Icon::TabsTop => svg.replace(
                        if color { "#007950" } else { "#226765" }, "#113e40",
                    ),
                    _ => svg,
                }
            }),
            Self::Place { icon, .. } => place_art::svg(icon, place_art::colors(icon)?),
        }
    }
}

/// A picture and the side in pixels it was drawn at.
type Key = (Picture, i32);

#[derive(Default)]
struct Drawn(HashMap<Key, Arc<RenderImage>>);

impl Global for Drawn {}

/// The icon of `look`, `side` wide.
pub(crate) fn icon(look: Look, side: Pixels) -> AnyElement {
    let small = side <= theme::scaled_px(SMALL_UP_TO);
    picture(Picture::File { look, small, flutto: crate::plugins::glass::flutto_files() }, side)
}

/// The large icon of `entry`'s type as `side` pixels each way, for a picture put together in the
/// background.
pub(crate) fn drawn_type(entry: &Entry, side: u32, renderer: &SvgRenderer) -> Option<Thumbnail> {
    let look = Look::of(arke_core::filetype::file_kind(entry), entry.extension());
    let picture = Picture::File { look, small: false, flutto: false };
    let image = render(picture, i32::try_from(side).ok()?, renderer)?;
    let mut rgba = image.as_bytes(0)?.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Thumbnail {
        width: side,
        height: side,
        rgba,
    })
}

/// The icon of a place, `side` wide; `None` for an icon that isn't one, a line in the text color.
pub(crate) fn place(icon: Icon, side: Pixels) -> Option<AnyElement> {
    // Match built-in shortcuts to their tiles, keeping custom and system icons upstream.
    if crate::plugins::glass::tile_art() != 1 {
        if icon == Icon::KfUser {
            return Some(picture(Picture::Frosted { icon, color: false, outline: false }, side));
        }
        if tile_svg(icon).is_some() {
            return tile(icon, side);
        }
    }
    if matches!(icon, Icon::KfHome | Icon::Settings | Icon::Shelf | Icon::Trash | Icon::TrashFull | Icon::Globe)
        && let Some(el) = control(icon, side)
    {
        return Some(el);
    }
    if crate::plugins::glass::flutto_files() && matches!(icon, Icon::Drive | Icon::NetDrive) {
        return Some(picture(Picture::Frosted { icon, color: false, outline: false }, side));
    }
    place_art::colors(icon)?;
    let dark = theme::is_dark();
    Some(picture(Picture::Place { icon, dark }, side))
}

fn tile_svg(icon: Icon) -> Option<&'static str> {
    Some(match icon {
        Icon::KfDesktop => include_str!("../assets/tiles/desktop.svg"),
        Icon::KfDownload => include_str!("../assets/tiles/download.svg"),
        Icon::KfDocuments => include_str!("../assets/tiles/documents.svg"),
        Icon::KfPictures => include_str!("../assets/tiles/pictures.svg"),
        Icon::KfMusic => include_str!("../assets/tiles/music.svg"),
        Icon::KfVideos => include_str!("../assets/tiles/videos.svg"),
        Icon::Folder => include_str!("../assets/tiles/folder.svg"),
        _ => return None,
    })
}

fn frosted_svg(icon: Icon) -> Option<&'static str> {
    let source = match icon {
        Icon::FileExt => include_str!("../assets/tiles/file-history.svg"),
        Icon::Folder => include_str!("../assets/tiles/folder-history.svg"),
        Icon::History => include_str!("../assets/tiles/closed-tab.svg"),
        Icon::Workspaces => include_str!("../assets/tiles/workspace.svg"),
        Icon::TabsSide => include_str!("../assets/tiles/side-tabs.svg"),
        Icon::TabsTop => include_str!("../assets/tiles/top-tabs.svg"),
        Icon::Sidebar => include_str!("../assets/tiles/sidebar.svg"),
        Icon::KfHome => include_str!("../assets/tiles/home.svg"),
        Icon::KfUser => include_str!("../assets/tiles/user.svg"),
        Icon::Settings => include_str!("../assets/tiles/controls.svg"),
        Icon::Globe => include_str!("../assets/tiles/globe.svg"),
        Icon::Shelf => include_str!("../assets/tiles/shelf.svg"),
        Icon::Trash => include_str!("../assets/tiles/bin.svg"),
        Icon::TrashFull => include_str!("../assets/tiles/bin-full.svg"),
        Icon::Pin => include_str!("../assets/tiles/pin.svg"),
        Icon::Drive => include_str!("../assets/tiles/drive.svg"),
        Icon::NetDrive => include_str!("../assets/tiles/nas.svg"),
        _ => return None,
    };
    Some(source)
}

pub(crate) fn tool(icon: Icon) -> Option<AnyElement> {
    control(icon, theme::icon() * 1.32)
}

/// Use the toolbar palette without changing the button's hit target.
pub(crate) fn control(icon: Icon, side: Pixels) -> Option<AnyElement> {
    let mode = crate::plugins::glass::tool_art();
    if mode == 1 {
        return None;
    }
    frosted_svg(icon)?;
    let color = mode == 2;
    // Keep a single extra cache entry per size, independent of the particular
    // window color. The same glyph outside the title retains its original art.
    let outline = match icon {
        Icon::Sidebar => theme::title_needs_outline(gpui::rgb(0x41627e), gpui::rgb(0x173650)),
        Icon::Workspaces => theme::title_needs_outline(gpui::rgb(0x426789), gpui::rgb(0x203f60)),
        Icon::TabsSide | Icon::TabsTop => theme::title_needs_outline(
            gpui::rgb(if color { 0x007950 } else { 0x226765 }), gpui::rgb(0x113e40),
        ),
        _ => false,
    };
    Some(picture(Picture::Frosted { icon, color, outline }, side))
}

pub(crate) fn tile(icon: Icon, side: Pixels) -> Option<AnyElement> {
    let mode = crate::plugins::glass::tile_art();
    tile_svg(icon)?;
    if mode == 1 {
        if icon == Icon::Folder {
            return Some(crate::explorer::arke_folder(side));
        }
        return Some(picture(Picture::Place { icon, dark: theme::is_dark() }, side));
    }
    Some(picture(Picture::Tile { icon, muted: mode == 3 }, side))
}

pub(crate) fn folder(side: Pixels) -> AnyElement {
    picture(Picture::Tile { icon: Icon::Folder, muted: crate::plugins::glass::frosted() }, side)
}

fn picture(picture: Picture, side: Pixels) -> AnyElement {
    let shown = img(move |window: &mut Window, cx: &mut App| {
        let px = (f32::from(side) * window.scale_factor()).round().max(1.) as i32;
        drawn((picture, px), window, cx).map(Ok)
    });
    let shown = shown.size(side).flex_none();
    match picture {
        Picture::File { .. } => shown.into_any_element(),
        Picture::Place { icon, .. } | Picture::Tile { icon, .. } | Picture::Frosted { icon, .. } => shown
            .debug_selector(move || format!("place-icon {icon:?}"))
            .into_any_element(),
    }
}

/// `picture` drawn `px` pixels each way.
fn render(picture: Picture, px: i32, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    let side = gpui::DevicePixels(px);
    renderer
        .parse_svg(picture.svg()?.as_bytes())
        .and_then(|svg| renderer.render_parsed(&svg, SvgSize::ExactSize(size(side, side))))
        .inspect_err(|err| log::warn!("icon {picture:?}: {err}"))
        .ok()
}

fn drawn(key: Key, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    if let Some(image) = cx.default_global::<Drawn>().0.get(&key) {
        return Some(Arc::clone(image));
    }
    let (picture, px) = key;
    let image = render(picture, px, &cx.svg_renderer())?;
    let kept = &mut cx.default_global::<Drawn>().0;
    let old = if kept.len() >= KEPT {
        std::mem::take(kept)
    } else {
        HashMap::new()
    };
    kept.insert(key, Arc::clone(&image));
    for (_, image) in old {
        // Also out of GPU memory; what is on screen is drawn again.
        cx.drop_image(image, Some(window));
    }
    Some(image)
}
