// Copyright (C) 2026 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Local illustrations only. Never read real files, pins or profile data.
use super::*;
use crate::components::{Button, ButtonVariant};
use gpui::{Div, rgb};
use std::time::Instant;

const SECONDS: f32 = 5.35;
pub(super) fn compact(window: &Window) -> bool {
    window.viewport_size().height < theme::scaled_px(700.)
        || window.viewport_size().width < theme::scaled_px(995.)
}
#[derive(Default)]
pub(super) struct Tour {
    width: f32,
    paused: Option<std::time::Duration>,
    initialized: bool,
    start: Option<Instant>,
    first_card: Option<usize>,
}

impl Tour {
    fn play(&mut self, first_card: Option<usize>, cx: &mut Context<Self>) {
        self.paused = None;
        self.first_card = first_card;
        self.start = Some(Instant::now());
        cx.notify();
    }
}

impl Render for Tour {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.initialized {
            self.initialized = true;
            if !cx.reduce_motion() {
                self.start = Some(Instant::now());
            }
        }
        let compact = compact(window);
        let cards = [
            (
                Icon::Image,
                t!("hover.group_preview"),
                t!("welcome.preview_tip"),
            ),
            (Icon::TabsTop, t!("sidebar.tabs"), t!("welcome.tabs_tip")),
            (
                Icon::Copy,
                t!("settings.group_file_ops"),
                t!("welcome.drop_tip"),
            ),
            (
                Icon::KfUser,
                t!("plugins.profiles"),
                t!("welcome.profile_tip"),
            ),
        ];
        let elapsed = self
            .paused
            .or_else(|| self.start.map(|s| s.elapsed()))
            .map_or(f32::INFINITY, |d| d.as_secs_f32());
        // With reduced motion, explicit playback still runs just once.
        let limit = if self.first_card.is_some() {
            1
        } else {
            cards.len()
        };
        let playing =
            elapsed.is_finite() && (!cx.reduce_motion() || elapsed < SECONDS * limit as f32);
        if playing && self.paused.is_none() {
            window.request_animation_frame();
        } else {
            self.start = None;
        }
        let phase = if playing {
            elapsed % (SECONDS * cards.len() as f32)
        } else {
            0.
        };
        let active = (self.first_card.unwrap_or(0) + (phase / SECONDS) as usize) % cards.len();
        let width = self.width;
        let cols = if width >= 784. {
            4
        } else if width >= 422. {
            2
        } else {
            1
        };
        let scale = ((width - (cols - 1) as f32 * 8.) / cols as f32 - 22.) / 214.;
        let scale = scale.clamp(0.35, if compact && cols < 4 { 0.78 } else { 1.15 });
        let entity = cx.weak_entity();
        let unit = f32::from(theme::scaled_px(1.));
        let measurement = gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let w = f32::from(bounds.size.width) / unit;
                if (w - width).abs() > 0.5 {
                    window.on_next_frame(move |_, cx| {
                        let _ = entity.update(cx, |this, cx| {
                            this.width = w;
                            cx.notify();
                        });
                    });
                }
            },
        )
        .absolute()
        .inset_0();
        let control = Button::new(
            "welcome-play",
            if self.paused.is_some() {
                t!("ops.resume")
            } else if playing {
                t!("ops.pause")
            } else {
                t!("welcome.replay")
            }
            .into_owned(),
        )
        .variant(ButtonVariant::Quiet)
        .key_stop()
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if let Some(offset) = this.paused.take() {
                this.start = Some(Instant::now() - offset);
                cx.notify()
            } else if playing {
                this.paused = this.start.take().map(|s| s.elapsed());
                cx.notify()
            } else {
                this.play(None, cx)
            }
        }));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .child(measurement)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_4())
                    .child(
                        line("welcome-lead", t!("welcome.lead").into_owned())
                            .min_w_0()
                            .flex_1()
                            .text_size(theme::fs_13())
                            .text_color(theme::text_muted()),
                    )
                    .child(control),
            )
            .child(
                div().grid().grid_cols(cols).gap(theme::s_8()).children(
                    cards
                        .into_iter()
                        .enumerate()
                        .map(|(i, (icon, title, tip))| {
                            let running = playing && active == i;
                            let time = if running { phase % SECONDS } else { SECONDS };
                            div()
                                .id(("welcome-demo", i))
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(if compact {
                                    theme::scaled_px(3.)
                                } else {
                                    theme::s_8()
                                })
                                .cursor_pointer()
                                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                                    if *over
                                        && !cx.reduce_motion()
                                        && this.paused.is_none()
                                        && !running
                                    {
                                        this.play(Some(i), cx);
                                    }
                                }))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.play(Some(i), cx)
                                }))
                                .rounded(theme::r_8())
                                .border_1()
                                .border_color(if running {
                                    theme::signal_line()
                                } else {
                                    theme::line()
                                })
                                .bg(theme::wash())
                                .p(theme::scaled_px(if compact { 6. } else { 10. }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(theme::s_8())
                                        .child(
                                            svg()
                                                .path(icon.path())
                                                .size(theme::scaled_px(17.))
                                                .flex_none()
                                                .text_color(theme::signal()),
                                        )
                                        .child(
                                            line(("welcome-feature", i), title.into_owned())
                                                .min_w_0()
                                                .font_weight(theme::FW_STRONG),
                                        ),
                                )
                                .child(scene(i, time, scale))
                                .child(
                                    line(("welcome-tip-text", i), tip.into_owned())
                                        .text_size(if compact {
                                            theme::scaled_px(11.5)
                                        } else {
                                            theme::fs_13()
                                        })
                                        .when(compact, |d| d.line_height(theme::scaled_px(15.)))
                                        .text_color(theme::text_muted()),
                                )
                        }),
                ),
            )
    }
}

fn scene(i: usize, t: f32, scale: f32) -> Div {
    let u = |v| theme::scaled_px(v * scale);
    let rect = |x, y, w, h| {
        div()
            .absolute()
            .left(u(x))
            .top(u(y))
            .w(u(w))
            .h(u(h))
            .rounded(u(4.))
    };
    let tile = |x, y, w, h| {
        rect(x, y, w, h)
            .bg(theme::surface())
            .border_1()
            .border_color(theme::line())
    };
    let glyph = |icon: Icon, color| {
        svg()
            .path(icon.path())
            .size(u(11.))
            .flex_none()
            .text_color(color)
    };
    let teal = theme::tour::tab();
    let gold = theme::tour::folder();
    let row = |x, y, w, name: String, folder: bool, selected: bool| {
        rect(x, y, w, 18.)
            .flex()
            .items_center()
            .px(u(3.))
            .gap(u(3.))
            .when(selected, |d| d.bg(theme::signal_wash()))
            .child(if folder {
                glyph(Icon::Folder, gold)
            } else {
                glyph(Icon::Image, theme::tour::image())
            })
            .child(div().min_w_0().truncate().child(name))
    };
    let tab = |x, y, w, name: String| {
        rect(x, y, w, 19.)
            .flex()
            .items_center()
            .px(u(4.))
            .bg(theme::wash())
            .child(div().truncate().child(name))
    };
    let done = |x, y| {
        rect(x, y, 15., 15.)
            .rounded(theme::R_FULL)
            .flex()
            .items_center()
            .justify_center()
            .bg(teal)
            .child(glyph(Icon::Check, theme::tour::on_color()))
    };
    let step = |a: f32, b: f32| {
        let f = ((t - a) / (b - a)).clamp(0., 1.);
        f * f * (3. - 2. * f)
    };
    let mut frame = div()
        .relative()
        .w(u(214.))
        .h(u(104.))
        .text_size(u(9.5))
        .line_height(u(14.))
        .text_color(theme::text())
        .whitespace_nowrap();
    let photos = || t!("place.pictures").into_owned();
    let docs = || t!("place.documents").into_owned();
    let videos = || t!("place.videos").into_owned();
    let (x, y) = match i {
        0 => {
            let second = t > 2.65 && t < 4.12;
            frame = frame
                .child(tile(4., 13., 82., 78.))
                .child(tab(9., 17., 72., photos()))
                .child(row(
                    8.,
                    39.,
                    74.,
                    "Coast.jpg".into(),
                    false,
                    !second && t > 0.9,
                ))
                .child(row(8., 60., 74., "Alps.jpg".into(), false, second));
            if t > 1.1 {
                let sky = if second { 0xae9bd6 } else { 0x74b3dd };
                frame = frame
                    .child(tile(94., 7., 116., 90.).opacity(step(1.1, 1.5)))
                    .child(tab(
                        98.,
                        10.,
                        108.,
                        if second { "Alps.jpg" } else { "Coast.jpg" }.into(),
                    ))
                    .child(
                        rect(98., 31., 108., 61.)
                            .overflow_hidden()
                            .bg(rgb(sky))
                            .child(
                                rect(if second { 20. } else { 76. }, 7., 17., 17.)
                                    .rounded(theme::R_FULL)
                                    .bg(theme::tour::sun()),
                            )
                            .child(
                                rect(-8., if second { 14. } else { 24. }, 68., 52.)
                                    .rounded(theme::R_FULL)
                                    .bg(theme::tour::ridge()),
                            )
                            .child(rect(42., 30., 90., 48.).rounded(theme::R_FULL).bg(theme::tour::hill()))
                            .child(rect(-5., 44., 118., 23.).bg(theme::tour::sea()))
                            .child(rect(51., 50., 32., 2.).bg(theme::tour::wave()))
                            .child(rect(43., 55., 23., 1.).bg(theme::tour::wave())),
                    );
            }
            (
                25. + 42. * step(0., 1.),
                85. - 36. * step(0., 1.) + 21. * (step(2.25, 2.65) - step(3.7, 4.12)),
            )
        }
        1 => {
            let group = step(2.6, 3.3);
            let top = 9. + 10. * group;
            frame = frame
                .child(tile(2., 4., 210., 96.))
                .child(tab(7. + 49. * group, top, 48., docs()))
                .child(tab(59. + 49. * group, top, 48., photos()))
                .child(tab(111. + 49. * group, top, 48., videos()))
                .child(row(9., 57., 147., "Plan.pdf".into(), false, false))
                .child(row(9., 76., 147., photos(), true, false));
            if group > 0. {
                frame = frame
                    .child(
                        tab(6., top, 47., "A  2 ▾".into())
                            .bg(teal)
                            .text_color(theme::tour::on_color())
                            .opacity(group),
                    )
                    .child(rect(57., top + 18., 98., 2.).bg(teal));
            }
            if t > 0.8 && t < 2.85 {
                frame = frame.child(
                    tab(7., 31., 68., t!("place.music").into_owned())
                        .bg(theme::signal_wash())
                        .opacity(step(0.8, 1.25) * (1. - group)),
                );
            }
            (
                180. - 142. * step(0.5, 2.7),
                19. + 23. * step(0.7, 1.4) - 13. * step(1.8, 2.8),
            )
        }
        2 => {
            const DROP: f32 = 2.35;
            const FINISH: f32 = 4.78;
            let drag = step(0.58, 1.92);
            let x = 57. + 118. * drag;
            let y = 52. - 26. * drag;
            frame = frame
                .child(tile(3., 10., 101., 84.))
                .child(tile(110., 10., 101., 84.))
                .child(rect(6., 13., 95., 24.).bg(theme::wash()))
                .child(rect(113., 13., 94., 24.).bg(theme::wash()));
            if (DROP..FINISH + 0.22).contains(&t) {
                let progress = step(DROP, FINISH);
                let fade = step(DROP, DROP + 0.14) * (1. - step(FINISH, FINISH + 0.22));
                for (left, width, up) in [(6., 95., true), (113., 94., false)] {
                    frame = frame.child(rect(left, 13., width, 24.).overflow_hidden().child(
                        crate::tab_transfer::welcome_water(up, progress, t - DROP, fade),
                    ));
                }
            }
            frame = frame
                .child(row(6., 16., 95., photos(), true, false))
                .child(row(
                    6.,
                    42.,
                    94.,
                    "Coast.jpg".into(),
                    false,
                    t > 0.42 && t < DROP,
                ))
                .child(row(6., 63., 94., "Alps.jpg".into(), false, false));
            if t > 1.1 && t < DROP {
                frame = frame
                    .child(tab(113., 15., 44., t!("op.move").into_owned()))
                    .child(
                        tab(159., 15., 49., t!("op.copy").into_owned())
                            .bg(teal)
                            .text_color(theme::tour::on_color()),
                    );
            } else {
                frame = frame.child(row(113., 16., 94., docs(), true, false));
            }
            if t > 0.58 && t < DROP {
                frame = frame.child(
                    row(x - 45., y + 7., 78., "Coast.jpg".into(), false, false)
                        .bg(theme::surface())
                        .border_1()
                        .border_color(theme::line()),
                );
            }
            if t >= FINISH {
                frame = frame
                    .child(row(114., 42., 92., "Coast.jpg".into(), false, true))
                    .child(done(190., 44.));
            }
            (x, y)
        }
        _ => {
            let switched = t >= 2.46;
            let main = || t!("profile.main").into_owned();
            let live = || t!("welcome.live").into_owned();
            frame = frame
                .child(tile(2., 5., 210., 94.))
                .child(
                    tab(7., 10., 64., if switched { live() } else { main() })
                        .bg(if switched { teal } else { theme::tour::profile() })
                        .text_color(theme::tour::on_color()),
                )
                .child(tab(
                    75.,
                    10.,
                    62.,
                    if switched { "Studio".into() } else { photos() },
                ))
                .child(tab(
                    140.,
                    10.,
                    65.,
                    if switched { videos() } else { docs() },
                ))
                .child(tab(7., 34., 62., t!("sidebar.favorites").into_owned()))
                .child(row(
                    6.,
                    54.,
                    65.,
                    if switched { "Demo".into() } else { photos() },
                    true,
                    false,
                ))
                .child(row(
                    6.,
                    74.,
                    65.,
                    if switched { "Clips".into() } else { docs() },
                    true,
                    false,
                ))
                .child(tab(
                    75.,
                    34.,
                    132.,
                    if switched {
                        r"C:\Users\••••••\Demo"
                    } else {
                        r"C:\Users\Haruka\Pics"
                    }
                    .into(),
                ))
                .child(row(
                    76.,
                    55.,
                    107.,
                    if switched { "Intro.jpg" } else { "Coast.jpg" }.into(),
                    false,
                    false,
                ))
                .child(row(
                    76.,
                    75.,
                    107.,
                    if switched { "Scene.jpg" } else { "Alps.jpg" }.into(),
                    false,
                    false,
                ));
            if t > 0.85 && !switched {
                frame = frame
                    .child(tile(5., 30., 98., 48.).shadow(theme::elev_1()))
                    .child(tab(8., 33., 92., main()))
                    .child(
                        tab(8., 54., 92., live())
                            .when(t > 1.7, |d| d.bg(teal).text_color(theme::tour::on_color())),
                    );
            }
            if switched {
                frame = frame.child(done(188., 74.).opacity(step(2.5, 3.)));
            }
            (
                109. - 68. * step(0., 0.85),
                73. - 52. * step(0., 0.85) + 42. * step(1., 1.95),
            )
        }
    };
    if t < 4.85 && (i != 2 || t < 2.35) {
        frame = frame.child(
            rect(x, y, 13., 13.)
                .rounded(theme::R_FULL)
                .border_2()
                .border_color(theme::tour::on_color())
                .bg(theme::tour::cursor())
                .shadow(theme::elev_1())
                .opacity(1. - step(4.3, 4.85)),
        );
    }
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::r_8())
        .bg(theme::wash())
        .overflow_hidden()
        .child(frame)
}
