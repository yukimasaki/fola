// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! libmpv client and software render API, used on one host thread.
use super::*;
#[repr(C)]
struct Param(i32, Ptr);
api! {
 m="libmpv-2.dll"; @
 m:mpv_create()->Ptr;
 m:mpv_set_option_string(Ptr,Text,Text)->i32;
 m:mpv_initialize(Ptr)->i32;
 m:mpv_terminate_destroy(Ptr)->();
 m:mpv_command(Ptr,*const Text)->i32;
 m:mpv_set_property_string(Ptr,Text,Text)->i32;
 m:mpv_get_property(Ptr,Text,i32,Ptr)->i32;
 m:mpv_wait_event(Ptr,f64)->*const i32;
 m:mpv_render_context_create(*mut Ptr,Ptr,*mut Param)->i32;
 m:mpv_render_context_free(Ptr)->();
 m:mpv_render_context_update(Ptr)->u64;
 m:mpv_render_context_render(Ptr,*mut Param)->i32;
 m:mpv_render_context_set_update_callback(Ptr,extern "C" fn(Ptr),Ptr)->();
}
static API: OnceLock<ResultOf<Api>> = OnceLock::new();
struct Mpv {
    a: &'static Api,
    h: Ptr,
    render: Ptr,
    size: [i32; 2],
}
extern "C" fn wake(_: Ptr) {} // the existing host already polls at TICK
impl Drop for Mpv {
    fn drop(&mut self) {
        if !self.render.is_null() {
            // SAFETY: context is owned by this client and released first.
            unsafe { (self.a.mpv_render_context_free)(self.render) };
        }
        // SAFETY: no other client or callback holds this handle.
        unsafe { (self.a.mpv_terminate_destroy)(self.h) };
    }
}
impl Mpv {
    fn get(&self, k: &CStr) -> Option<f64> {
        let mut v = 0f64;
        // SAFETY: MPV_FORMAT_DOUBLE returns one f64.
        let r = unsafe { (self.a.mpv_get_property)(self.h, k.as_ptr(), 5, (&raw mut v).cast()) };
        (r >= 0 && v.is_finite()).then_some(v)
    }
    fn flag(&self, k: &CStr) -> bool {
        let mut v = 0i32;
        // SAFETY: MPV_FORMAT_FLAG returns an int.
        let r = unsafe { (self.a.mpv_get_property)(self.h, k.as_ptr(), 3, (&raw mut v).cast()) };
        r >= 0 && v != 0
    }
    fn set(&self, k: &CStr, value: &str) {
        let Ok(value) = CString::new(value) else {
            return;
        };
        // SAFETY: both strings live through the synchronous call.
        unsafe { (self.a.mpv_set_property_string)(self.h, k.as_ptr(), value.as_ptr()) };
    }
    fn cmd(&self, parts: &[&CStr]) -> i32 {
        let mut args: Vec<_> = parts.iter().map(|s| s.as_ptr()).collect();
        args.push(std::ptr::null());
        // SAFETY: NULL-terminated argv borrowed for this command only.
        unsafe { (self.a.mpv_command)(self.h, args.as_ptr()) }
    }
    fn event(&self, wait: f64) -> i32 {
        // SAFETY: only this decoder owner reads events from the live mpv handle.
        let event = unsafe { (self.a.mpv_wait_event)(self.h, wait) };
        // SAFETY: the first field is the event ID. Copy it before the next call.
        // A missing event is treated as MPV_EVENT_SHUTDOWN.
        unsafe { event.as_ref() }.copied().unwrap_or(1)
    }
}
pub(super) fn open(path: &str) -> ResultOf<(Box<dyn Decoder>, Info)> {
    let a = API.get_or_init(load).as_ref().map_err(Clone::clone)?;
    // SAFETY: constructor has no parameters.
    let h = unsafe { (a.mpv_create)() };
    if h.is_null() {
        return Err("mpv_create".into());
    }
    let mut player = Mpv {
        a,
        h,
        render: null_mut(),
        size: [0; 2],
    };
    for (name, value) in [
        (c"config", c"no"),
        (c"load-scripts", c"no"),
        (c"ytdl", c"no"),
        (c"access-references", c"no"),
        (c"autoload-files", c"no"),
        (c"pause", c"yes"),
        (c"keep-open", c"yes"),
        (c"vo", c"libmpv"),
        (c"hwdec", c"auto-safe"),
        (c"terminal", c"no"),
        (c"sub-auto", c"no"),
    ] {
        // SAFETY: live client and static C strings.
        if unsafe { (a.mpv_set_option_string)(h, name.as_ptr(), value.as_ptr()) } < 0 {
            return Err(format!("mpv option {name:?}"));
        }
    }
    // SAFETY: configured client initialized once.
    if unsafe { (a.mpv_initialize)(h) } < 0 {
        return Err("mpv_initialize".into());
    }
    let mut api = [
        Param(1, c"sw".as_ptr().cast_mut().cast()),
        Param(0, null_mut()),
    ];
    // SAFETY: terminated API_TYPE parameter array and valid out pointer.
    if unsafe { (a.mpv_render_context_create)(&raw mut player.render, h, api.as_mut_ptr()) } < 0 {
        return Err("mpv render".into());
    }
    // SAFETY: static callback has no user pointer.
    unsafe { (a.mpv_render_context_set_update_callback)(player.render, wake, null_mut()) };
    let path = CString::new(path).map_err(|e| e.to_string())?;
    if player.cmd(&[c"loadfile", &path]) < 0 {
        return Err("mpv loadfile".into());
    }
    let start = Instant::now();
    loop {
        if start.elapsed() > OPEN_TIMEOUT {
            return Err("mpv timeout".into());
        }
        match player.event(0.02) {
            21 => break,
            7 | 1 => return Err("mpv open".into()),
            _ => {}
        }
    }
    let width = player.get(c"dwidth").unwrap_or_default() as u32;
    let height = player.get(c"dheight").unwrap_or_default() as u32;
    let info = Info {
        width,
        height,
        duration: player.get(c"duration"),
        audio: player.get(c"aid").is_some(),
    };
    info.bytes()?;
    player.size = [width as i32, height as i32];
    Ok((Box::new(player), info))
}
impl Decoder for Mpv {
    fn play(&self) {
        self.set(c"pause", "no")
    }
    fn pause(&self) {
        self.set(c"pause", "yes")
    }
    fn seek(&self, s: f64) {
        if let Ok(time) = CString::new(s.to_string()) {
            self.cmd(&[c"seek", &time, c"absolute+exact"]);
        }
    }
    fn rate(&self, s: f64) {
        self.set(c"speed", &s.to_string())
    }
    fn frame(&self, f: bool) {
        self.cmd(&[if f { c"frame-step" } else { c"frame-back-step" }]);
    }
    fn set_volume(&self, v: f64) {
        self.set(c"volume", &(v * 100.).to_string())
    }
    fn set_muted(&self, v: bool) {
        self.set(c"mute", if v { "yes" } else { "no" })
    }
    fn position(&self) -> f64 {
        self.get(c"time-pos").unwrap_or_default()
    }
    fn ended(&self) -> ResultOf<bool> {
        loop {
            match self.event(0.) {
                0 => break,
                1 | 7 => return Err("mpv stopped".into()),
                _ => {}
            }
        }
        Ok(self.flag(c"eof-reached"))
    }
    fn pixels(&mut self, dst: &mut [u8]) -> ResultOf<bool> {
        // SAFETY: unique live render context, polled by its owner.
        if unsafe { (self.a.mpv_render_context_update)(self.render) } & 1 == 0 {
            return Ok(false);
        }
        let mut pitch = self.size[0] as usize * 4;
        if dst.len() != pitch * self.size[1] as usize {
            return Err("mpv stride".into());
        }
        let mut args = [
            Param(17, self.size.as_mut_ptr().cast()),
            Param(18, c"bgr0".as_ptr().cast_mut().cast()),
            Param(19, (&raw mut pitch).cast()),
            Param(20, dst.as_mut_ptr().cast()),
            Param(0, null_mut()),
        ];
        // SAFETY: terminated SW rendering parameters, checked BGRA buffer and size.
        if unsafe { (self.a.mpv_render_context_render)(self.render, args.as_mut_ptr()) } < 0 {
            return Err("mpv frame".into());
        }
        for a in dst[3..].iter_mut().step_by(4) {
            *a = 255;
        }
        Ok(true)
    }
}
