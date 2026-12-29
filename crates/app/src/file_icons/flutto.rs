// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Compact type glyphs share a folded sheet. Unknown types retain extension lettering.
use arke_core::file_look::{Art, Look};

pub(super) fn svg(look: &Look, small: bool) -> String {
    let (light, dark, glyph) = match look.art {
        Art::Doc => ("80b6ec","235294","M6 9h6M6 12h10M6 15h10M6 18h7"),
        Art::Sheet | Art::Csv => ("69bb9b","17694c","M6 10h12v9H6zM6 14h12M11 10v9"),
        Art::Slides => ("edaa77","af4824","M6 10h12v7H6zM12 17v3M9 20h6"),
        Art::Pdf => ("ee867b","ac273b","M7 18C11 15 14 6 11 7S12 16 17 16C19 14 12 13 7 18Z"),
        Art::Photo | Art::Raw | Art::Layers | Art::Vector =>
            ("c692d9","71418d","M5 17l4-5 4 4 2-2 3 3M8 8h.4"),
        Art::Video => ("ee9785","ac394f","M9 9l7 5-7 4z"),
        Art::Audio | Art::Playlist => ("56bdbe","086467","M10 17V10l6-1v7M10 17H7v2h3zM16 16h-3v2h3z"),
        Art::Archive => ("e2ad62","95581e","M9 3h2M11 6h2M9 9h2M11 12h2M9 15h4v4H9z"),
        Art::App | Art::Installer => ("769bd1","2d416c","M6 9h12v10H6zM6 12h12M10 15l3 1.5-3 1.5"),
        Art::Code | Art::Script => ("669ac5","304b70","M9 10l-4 4 4 4M15 10l4 4-4 4"),
        Art::Text | Art::Log => ("95aabe","46596e","M6 10h11M6 14h11M6 18h7"),
        _ => return crate::file_art::svg(look, small),
    };
    let weight = if small { 2. } else { 1.55 };
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">
        <defs><linearGradient id="ink" x2="0%" y2="100%"><stop stop-color="#{light}"/><stop offset="1" stop-color="#{dark}"/></linearGradient></defs>
        <path fill="url(#ink)" d="M5 1h9l7 7v12q0 3-3 3H5q-2 0-2-3V4q0-3 2-3Z"/>
        <path fill="white" opacity=".72" d="M14 1v5q0 2 2 2h5Z"/>
        <path fill="none" stroke="white" stroke-width="{weight}" stroke-linejoin="round" stroke-linecap="round" d="{glyph}"/>
    </svg>"##)
}
