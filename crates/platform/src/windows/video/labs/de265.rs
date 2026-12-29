// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Windows demux and audio with the private libde265 bridge.
use super::*;

#[repr(C)]
#[derive(Default)]
struct Metadata {
    duration: f64,
    width: u32,
    height: u32,
    audio: u32,
}
api! {
 d="de265/isark-de265.dll"; @
 d:isark_open(*const u16,*mut Metadata,*mut Ptr)->i32;
 d:isark_close(Ptr)->();
 d:isark_control(Ptr,u32,f64)->f64;
 d:isark_pixels_scaled(Ptr,*mut u8,usize,u32,u32)->i32;
}
static API: OnceLock<ResultOf<Api>> = OnceLock::new();
struct Player265 {
    api: &'static Api,
    handle: Ptr,
    output: (u32, u32),
    _mf: MediaFoundation,
}
impl Drop for Player265 {
    fn drop(&mut self) {
        // SAFETY: uniquely owned until close; MF and COM are still active.
        unsafe { (self.api.isark_close)(self.handle) };
    }
}
pub(super) const OTHER: &str = "not an HEVC stream";
pub(super) fn open(path: &str) -> ResultOf<(Box<dyn Decoder>, Info)> {
    let api = API.get_or_init(load).as_ref().map_err(Clone::clone)?;
    let mf = MediaFoundation::start().map_err(|e| e.to_string())?;
    let file = arke_core::wide(path);
    let mut meta = Metadata::default();
    let mut handle = null_mut();
    // SAFETY: terminated path and writable outputs live throughout open.
    let status = unsafe { (api.isark_open)(file.as_ptr(), &mut meta, &mut handle) };
    if status == 1 {
        return Err(OTHER.into());
    }
    if status != 0 || handle.is_null() {
        return Err(format!("libde265 open {status:#x}"));
    }
    Ok((
        Box::new(Player265 {
            api,
            handle,
            output: (meta.width, meta.height),
            _mf: mf,
        }),
        Info {
            width: meta.width,
            height: meta.height,
            audio: meta.audio != 0,
            duration: (meta.duration > 0.).then_some(meta.duration),
        },
    ))
}
impl Player265 {
    fn control(&self, op: u32, v: f64) -> f64 {
        // SAFETY: host thread serializes all calls on this live handle.
        unsafe { (self.api.isark_control)(self.handle, op, v) }
    }
}
impl Decoder for Player265 {
    fn play(&self) {
        self.control(1, 0.);
    }
    fn pause(&self) {
        self.control(2, 0.);
    }
    fn seek(&self, s: f64) {
        self.control(3, s);
    }
    fn rate(&self, s: f64) {
        self.control(4, s);
    }
    fn frame(&self, f: bool) {
        self.control(5, if f { 1. } else { -1. });
    }
    fn set_volume(&self, v: f64) {
        self.control(6, v);
    }
    fn set_muted(&self, v: bool) {
        self.control(7, if v { 1. } else { 0. });
    }
    fn position(&self) -> f64 {
        self.control(8, 0.)
    }
    fn ended(&self) -> ResultOf<bool> {
        Ok(self.control(9, 0.) > 0.)
    }
    fn output(&mut self, width: u32, height: u32) {
        self.output = (width, height);
    }
    fn pixels(&mut self, dst: &mut [u8]) -> ResultOf<bool> {
        // SAFETY: bridge checks the writable BGRA slice length, no pointer retained.
        match unsafe {
            (self.api.isark_pixels_scaled)(
                self.handle,
                dst.as_mut_ptr(),
                dst.len(),
                self.output.0,
                self.output.1,
            )
        } {
            0 => Ok(false),
            1 => Ok(true),
            e => Err(format!("libde265 frame {e:#x}")),
        }
    }
}
