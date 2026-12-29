// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GStreamer 1.x playbin + appsink. Frames are clocked by the sink.
use super::*;
api! {
 g="gst/bin/gstreamer-1.0-0.dll";
 app="gst/bin/gstapp-1.0-0.dll";
 glib="gst/bin/glib-2.0-0.dll";
 obj="gst/bin/gobject-2.0-0.dll";
 @
 g:gst_init_check(Ptr,Ptr,Ptr)->i32;
 g:gst_element_factory_make(Text,Text)->Ptr;
 g:gst_object_ref_sink(Ptr)->Ptr;
 g:gst_object_unref(Ptr)->();
 g:gst_filename_to_uri(Text,Ptr)->*mut std::ffi::c_char;
 glib:g_free(Ptr)->();
 g:gst_util_set_object_arg(Ptr,Text,Text)->();
 g:gst_caps_from_string(Text)->Ptr;
 g:gst_caps_unref(Ptr)->();
 g:gst_element_get_bus(Ptr)->Ptr;
 g:gst_bus_pop_filtered(Ptr,u32)->Ptr;
 g:gst_message_unref(Ptr)->();
 g:gst_element_set_state(Ptr,i32)->i32;
 g:gst_element_query_duration(Ptr,i32,*mut i64)->i32;
 g:gst_element_query_position(Ptr,i32,*mut i64)->i32;
 g:gst_element_seek(Ptr,f64,i32,u32,i32,i64,i32,i64)->i32;
 g:gst_sample_unref(Ptr)->();
 g:gst_sample_get_buffer(Ptr)->Ptr;
 g:gst_sample_get_caps(Ptr)->Ptr;
 g:gst_caps_get_structure(Ptr,u32)->Ptr;
 g:gst_structure_get_fraction(Ptr,Text,*mut i32,*mut i32)->i32;
 g:gst_structure_get_int(Ptr,Text,*mut i32)->i32;
 g:gst_buffer_extract(Ptr,usize,Ptr,usize)->usize;
 g:gst_buffer_get_size(Ptr)->usize;
 app:gst_app_sink_set_caps(Ptr,Ptr)->();
 app:gst_app_sink_try_pull_preroll(Ptr,u64)->Ptr;
 app:gst_app_sink_try_pull_sample(Ptr,u64)->Ptr;
 app:gst_app_sink_is_eos(Ptr)->i32;
 obj:g_object_set(Ptr,Text,...)->();
 obj:g_object_get(Ptr,Text,...)->();
}
static API: OnceLock<ResultOf<Api>> = OnceLock::new();
struct Gst {
    a: &'static Api,
    pipe: Ptr,
    sink: Ptr,
    bus: Ptr,
    first: Cell<Ptr>,
    speed: Cell<f64>,
    step: Cell<f64>,
    size: (u32, u32),
}
const TIME: i32 = 3;
const SECOND: f64 = 1_000_000_000.;
impl Drop for Gst {
    fn drop(&mut self) {
        // SAFETY: the live playbin must stop streaming before the last sample is released.
        unsafe { (self.a.gst_element_set_state)(self.pipe, 1) };
        self.clear();
        // SAFETY: get_bus transferred one reference to us.
        unsafe { (self.a.gst_object_unref)(self.bus) };
        // SAFETY: release the playbin reference sunk in open.
        unsafe { (self.a.gst_object_unref)(self.pipe) };
        // SAFETY: the appsink has its own reference, independent of playbin.
        unsafe { (self.a.gst_object_unref)(self.sink) };
    }
}
impl Gst {
    fn clear(&self) {
        let p = self.first.replace(null_mut());
        if !p.is_null() {
            // SAFETY: the first sample owns exactly one reference.
            unsafe { (self.a.gst_sample_unref)(p) };
        }
    }
    fn property(&self, k: &CStr, value: &str) {
        if let Ok(s) = CString::new(value) {
            // SAFETY: live playbin, both strings borrowed during the call.
            unsafe { (self.a.gst_util_set_object_arg)(self.pipe, k.as_ptr(), s.as_ptr()) };
        }
    }
    fn dimensions(&self, sample: Ptr) -> ResultOf<(u32, u32)> {
        // SAFETY: both callers retain the non-null video sample throughout this call.
        let caps = unsafe { (self.a.gst_sample_get_caps)(sample) };
        if caps.is_null() {
            return Err("missing video caps".into());
        }
        // SAFETY: borrow the first negotiated structure while its sample is live.
        let data = unsafe { (self.a.gst_caps_get_structure)(caps, 0) };
        if data.is_null() {
            return Err("invalid caps".into());
        }
        let dimension = |key: &CStr| {
            let mut n = 0;
            // SAFETY: data is borrowed from caps and n is a writable gint.
            let ok = unsafe { (self.a.gst_structure_get_int)(data, key.as_ptr(), &raw mut n) };
            (ok != 0 && n > 0).then_some(n as u32).ok_or("invalid caps")
        };
        let size = (dimension(c"width")?, dimension(c"height")?);
        if self.size.0 == 0 {
            let (mut n, mut d) = (0, 0);
            // SAFETY: the numerator and denominator are distinct writable gints.
            let found = unsafe {
                (self.a.gst_structure_get_fraction)(
                    data,
                    c"framerate".as_ptr(),
                    &raw mut n,
                    &raw mut d,
                )
            };
            if found != 0 && n > 0 && d > 0 {
                self.step.set(f64::from(d) / f64::from(n));
            }
        }
        Ok(size)
    }
}
pub(super) fn open(path: &str) -> ResultOf<(Box<dyn Decoder>, Info)> {
    let a = API
        .get_or_init(|| {
            let a = load()?;
            // SAFETY: no argv or error out parameter, initialized once per host.
            if unsafe { (a.gst_init_check)(null_mut(), null_mut(), null_mut()) } == 0 {
                return Err("gst_init".into());
            }
            Ok(a)
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let file = CString::new(path).map_err(|e| e.to_string())?;
    let element = |name: &CStr| {
        // SAFETY: the factory name is a static C string. No custom element name.
        let ptr = unsafe { (a.gst_element_factory_make)(name.as_ptr(), std::ptr::null()) };
        if !ptr.is_null() {
            // SAFETY: take ownership of this non-null floating element reference.
            unsafe { (a.gst_object_ref_sink)(ptr) };
        }
        ptr
    };
    let pipe = element(c"playbin");
    if pipe.is_null() {
        return Err("missing playbin".into());
    }
    let sink = element(c"appsink");
    if sink.is_null() {
        // SAFETY: no player took ownership on this failure path.
        unsafe { (a.gst_object_unref)(pipe) };
        return Err("missing appsink".into());
    }
    // SAFETY: pipe is a live playbin. The returned reference belongs to the player.
    let bus = unsafe { (a.gst_element_get_bus)(pipe) };
    if bus.is_null() {
        // SAFETY: neither element has been handed to the player yet.
        unsafe { (a.gst_object_unref)(sink) };
        // SAFETY: release the remaining owned playbin.
        unsafe { (a.gst_object_unref)(pipe) };
        return Err("missing gst bus".into());
    }
    let mut player = Gst {
        a,
        pipe,
        sink,
        bus,
        first: Cell::new(null_mut()),
        step: Cell::new(1. / 30.),
        speed: Cell::new(1.),
        size: (0, 0),
    };
    // SAFETY: file is a terminated path. We free the returned GLib allocation.
    let uri = unsafe { (a.gst_filename_to_uri)(file.as_ptr(), null_mut()) };
    if uri.is_null() {
        return Err("invalid file URI".into());
    }
    // SAFETY: the property list is terminated. Values are a URI, sink and flags.
    unsafe {
        (a.g_object_set)(
            pipe,
            c"uri".as_ptr(),
            uri,
            c"video-sink".as_ptr(),
            sink,
            c"flags".as_ptr(),
            3u32,
            std::ptr::null::<u8>(),
        )
    };
    // SAFETY: playbin copied the URI during g_object_set.
    unsafe { (a.g_free)(uri.cast()) };
    // SAFETY: the fixed caps specification is NUL-terminated.
    let caps = unsafe {
        (a.gst_caps_from_string)(c"video/x-raw,format=BGRA,pixel-aspect-ratio=1/1".as_ptr())
    };
    if caps.is_null() {
        return Err("invalid gst caps".into());
    }
    // SAFETY: both the appsink and caps are live for this synchronous call.
    unsafe { (a.gst_app_sink_set_caps)(sink, caps) };
    // SAFETY: the sink retains its own caps reference.
    unsafe { (a.gst_caps_unref)(caps) };
    // SAFETY: the terminated list contains a guint and two gboolean values.
    unsafe {
        (a.g_object_set)(
            sink,
            c"max-buffers".as_ptr(),
            2u32,
            c"drop".as_ptr(),
            1i32,
            c"wait-on-eos".as_ptr(),
            0i32,
            std::ptr::null::<u8>(),
        )
    };
    // SAFETY: transition our live playbin to PAUSED for preroll.
    if unsafe { (a.gst_element_set_state)(pipe, 3) } == 0 {
        return Err("gst pause".into());
    }
    let start = Instant::now();
    loop {
        // SAFETY: the returned sample is adopted by player.first.
        let sample = unsafe { (a.gst_app_sink_try_pull_preroll)(sink, 20_000_000) };
        if !sample.is_null() {
            player.first.set(sample);
            break;
        }
        if player.ended()? || start.elapsed() > OPEN_TIMEOUT {
            return Err("gst preroll".into());
        }
    }
    let (width, height) = player.dimensions(player.first.get())?;
    player.size = (width, height);
    let mut duration = 0i64;
    // SAFETY: the time output is a writable gint64.
    unsafe { (a.gst_element_query_duration)(pipe, TIME, &raw mut duration) };
    let mut audio = 0i32;
    // SAFETY: n-audio writes one gint and the list is terminated.
    unsafe {
        (a.g_object_get)(
            pipe,
            c"n-audio".as_ptr(),
            &raw mut audio,
            std::ptr::null::<u8>(),
        )
    };
    let info = Info {
        width,
        height,
        duration: (duration > 0).then_some(duration as f64 / SECOND),
        audio: audio > 0,
    };
    Ok((Box::new(player), info))
}
impl Decoder for Gst {
    fn play(&self) {
        // SAFETY: live pipeline; PLAYING.
        unsafe { (self.a.gst_element_set_state)(self.pipe, 4) };
    }
    fn pause(&self) {
        // SAFETY: live pipeline; PAUSED.
        unsafe { (self.a.gst_element_set_state)(self.pipe, 3) };
    }
    fn seek(&self, s: f64) {
        self.clear();
        // SAFETY: time-based flushing accurate seek with no new stop position.
        unsafe {
            (self.a.gst_element_seek)(
                self.pipe,
                self.speed.get(),
                TIME,
                3,
                1,
                (s * SECOND) as i64,
                0,
                -1,
            )
        };
    }
    fn rate(&self, s: f64) {
        self.speed.set(s);
        self.seek(self.position())
    }
    fn frame(&self, f: bool) {
        self.seek((self.position() + if f { self.step.get() } else { -self.step.get() }).max(0.))
    }
    fn set_volume(&self, v: f64) {
        self.property(c"volume", &v.to_string())
    }
    fn set_muted(&self, v: bool) {
        self.property(c"mute", if v { "true" } else { "false" })
    }
    fn position(&self) -> f64 {
        let mut time = 0;
        // SAFETY: output points to one signed nanosecond count.
        unsafe { (self.a.gst_element_query_position)(self.pipe, TIME, &mut time) };
        time.max(0) as f64 / SECOND
    }
    fn ended(&self) -> ResultOf<bool> {
        // SAFETY: poll the owned bus for an error message.
        let msg = unsafe { (self.a.gst_bus_pop_filtered)(self.bus, 2) };
        if !msg.is_null() {
            // SAFETY: the popped message transferred one reference.
            unsafe { (self.a.gst_message_unref)(msg) };
            return Err("gst playback error".into());
        }
        // SAFETY: self owns the appsink until Drop.
        Ok(self.size.0 != 0 && unsafe { (self.a.gst_app_sink_is_eos)(self.sink) } != 0)
    }
    fn pixels(&mut self, dst: &mut [u8]) -> ResultOf<bool> {
        let mut p = self.first.replace(null_mut());
        if p.is_null() {
            // SAFETY: a successful pull transfers an owned sample.
            p = unsafe { (self.a.gst_app_sink_try_pull_sample)(self.sink, 0) };
        }
        if p.is_null() {
            // SAFETY: the paused sink may have a preroll sample instead.
            p = unsafe { (self.a.gst_app_sink_try_pull_preroll)(self.sink, 0) };
        }
        if p.is_null() {
            return Ok(false);
        }
        // SAFETY: p is retained through the last buffer access.
        let buf = unsafe { (self.a.gst_sample_get_buffer)(p) };
        let ok = self.dimensions(p).ok() == Some(self.size)
            && !buf.is_null()
            // SAFETY: the buffer belongs to the retained sample.
            && unsafe { (self.a.gst_buffer_get_size)(buf) } == dst.len()
            // SAFETY: the validated size equals the exclusive destination slice.
            && unsafe { (self.a.gst_buffer_extract)(buf, 0, dst.as_mut_ptr().cast(), dst.len()) } == dst.len();
        // SAFETY: release the sole reference taken from first or the appsink.
        unsafe { (self.a.gst_sample_unref)(p) };
        if ok {
            Ok(true)
        } else {
            Err("unexpected gst frame layout".into())
        }
    }
}
