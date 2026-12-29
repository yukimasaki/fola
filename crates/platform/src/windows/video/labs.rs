// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Optional video engines. Only the isolated video host loads native libraries.
use super::*;
use std::{
    cell::Cell,
    ffi::{CStr, CString, c_void},
    path::PathBuf,
    ptr::null_mut,
    sync::OnceLock,
};

type Ptr = *mut c_void;
type Text = *const std::ffi::c_char;
type ResultOf<T> = Result<T, String>;
const ENGINES: [&str; 4] = ["Media Foundation", "GStreamer", "libmpv", "libde265"];
fn config() -> Option<PathBuf> {
    Some(
        crate::paths::base_dir()?
            .join("Labs")
            .join("video-engine.txt"),
    )
}
/// The persisted selection applies to the next video, including a reused host.
pub fn selected() -> &'static str {
    let choice = config()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    ENGINES
        .into_iter()
        .find(|name| choice.trim() == *name)
        .unwrap_or(ENGINES[0])
}
/// The option is read only when opening a video or showing settings.
pub fn preview_scaling() -> bool {
    selected() == ENGINES[3]
        && config()
            .and_then(|p| std::fs::read_to_string(p.with_file_name("de265-scale.txt")).ok())
            .is_some_and(|s| s.trim() == "1")
}
/// Persist the optional output scaling mode without changing the active session.
pub fn set_preview_scaling(on: bool) -> std::io::Result<()> {
    let path = config().ok_or_else(|| std::io::Error::other("Labs path"))?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(
        path.with_file_name("de265-scale.txt"),
        if on { "1" } else { "0" },
    )
}
/// Cycle through the installed backends. Never load a DLL into the settings window.
pub fn cycle() -> std::io::Result<()> {
    let path = config().ok_or_else(|| std::io::Error::other("Labs path"))?;
    let i = ENGINES
        .iter()
        .position(|name| *name == selected())
        .unwrap_or_default();
    let next = (1..=ENGINES.len())
        .map(|n| (i + n) % ENGINES.len())
        .find(|&j| match j {
            1 => root().join("gst/bin/gstreamer-1.0-0.dll").is_file(),
            2 => root().join("libmpv-2.dll").is_file(),
            3 => root().join("de265/isark-de265.dll").is_file(),
            _ => true,
        })
        .unwrap_or_default();
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, ENGINES[next])
}
fn root() -> PathBuf {
    std::env::current_exe()
        .expect("video host path")
        .with_file_name("VideoLabs")
}
/// Limit GStreamer discovery to the private runtime, not third-party plugin paths.
pub fn configure_host(command: &mut std::process::Command) {
    let gst = root().join("gst");
    if !gst.is_dir() {
        return;
    }
    let mut paths = vec![gst.join("bin")];
    if let Some(dir) = std::env::var_os("SystemRoot") {
        paths.push(PathBuf::from(dir).join("System32"));
    }
    if let Ok(path) = std::env::join_paths(paths) {
        command.env("PATH", path);
    }
    command
        .env("GST_PLUGIN_SYSTEM_PATH_1_0", gst.join("lib/gstreamer-1.0"))
        .env(
            "GST_PLUGIN_SCANNER_1_0",
            gst.join("libexec/gstreamer-1.0/gst-plugin-scanner.exe"),
        )
        .env_remove("GST_PLUGIN_PATH")
        .env_remove("GST_PLUGIN_PATH_1_0")
        .env_remove("GST_PLUGIN_SCANNER")
        .env_remove("GST_PLUGIN_SYSTEM_PATH");
    if let Some(path) = config() {
        command.env("GST_REGISTRY_1_0", path.with_file_name("gst-registry.bin"));
    }
}
fn module(name: &str) -> ResultOf<windows::Win32::Foundation::HMODULE> {
    use windows::Win32::System::LibraryLoader::*;
    let path = root().join(name.replace("/", "\\"));
    let wide = arke_core::wide(path);
    // SAFETY: private, absolute, nul-terminated path. Retain until the host exits.
    unsafe {
        LoadLibraryExW(
            PCWSTR(wide.as_ptr()),
            None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    }
    .map_err(|e| format!("{name}: {e}"))
}
macro_rules! api {
    ($($handle:ident=$file:literal;)+ @ $($lib:ident:$name:ident($($arg:tt)*) -> $out:ty;)+) => {
        struct Api { $($name: unsafe extern "C" fn($($arg)*) -> $out,)+ }
        fn load()->ResultOf<Api>{$(let $handle=module($file)?;)+ Ok(Api { $($name: {
            // SAFETY: module lives until exit and symbol is a static C string.
            let raw=unsafe{windows::Win32::System::LibraryLoader::GetProcAddress($lib,windows::core::PCSTR(concat!(stringify!($name),"\0").as_ptr()))}.ok_or_else(||stringify!($name).to_owned())?;
            // SAFETY: exact exported C signatures for the pinned runtime.
            unsafe{std::mem::transmute::<unsafe extern "system" fn()->isize,unsafe extern "C" fn($($arg)*) -> $out>(raw)}
        },)+ }) }
    }
}
mod de265;
mod gst;
mod mpv;

trait Decoder {
    fn play(&self);
    fn pause(&self);
    fn seek(&self, seconds: f64);
    fn set_volume(&self, level: f64);
    fn set_muted(&self, muted: bool);
    fn rate(&self, speed: f64);
    fn frame(&self, forward: bool);
    fn position(&self) -> f64;
    fn ended(&self) -> ResultOf<bool>;
    fn output(&mut self, _width: u32, _height: u32) {}
    fn pixels(&mut self, dst: &mut [u8]) -> ResultOf<bool>;
}
#[derive(Clone, Copy)]
struct Info {
    width: u32,
    height: u32,
    duration: Option<f64>,
    audio: bool,
}
impl Info {
    fn bytes(&self) -> ResultOf<usize> {
        if self.width == 0
            || self.height == 0
            || self.width > 8192
            || self.height > 8192
            || self.width * self.height > 34_000_000
        {
            return Err("invalid frame size".into());
        }
        Ok((self.width * self.height * 4) as usize)
    }
}
struct Scaling {
    source: Info,
    pid: u32,
    device: ID3D11Device,
    pending: Cell<Option<(u32, u32)>>,
}
impl Info {
    fn fit(mut self, w: u32, h: u32) -> Self {
        if w > 0 && h > 0 && (w < self.width || h < self.height) {
            let scale = (w as f64 / self.width as f64).min(h as f64 / self.height as f64);
            self.width = ((self.width as f64 * scale).round() as u32).max(1);
            self.height = ((self.height as f64 * scale).round() as u32).max(1);
        }
        self
    }
}
struct External {
    scaling: Option<Scaling>,
    decoder: Box<dyn Decoder>,
    context: ID3D11DeviceContext,
    upload: ID3D11Texture2D,
    ring: Vec<Slot>,
    bytes: Vec<u8>,
    pitch: u32,
    next: usize,
    playing: Cell<bool>,
    ended: Cell<bool>,
    previous: bool,
    error: Option<String>,
    _com: Mta,
}
impl External {
    fn open(request: &OpenRequest<'_>, engine: &str) -> Result<(Self, Opened), VideoError> {
        let com = Mta::init()?;
        let (device, adapter_luid) = device_on(request.adapter_luid)?;
        // SAFETY: the context is used only on this host thread.
        let context = unsafe { device.GetImmediateContext() }.map_err(adapter("context"))?;
        let path = request
            .path
            .to_str()
            .ok_or_else(|| VideoError::Media("invalid Unicode".into()))?;
        let (mut decoder, info) = if engine == ENGINES[1] {
            gst::open(path)
        } else if engine == ENGINES[3] {
            de265::open(path)
        } else {
            mpv::open(path)
        }
        .map_err(VideoError::Media)?;
        let scaling = (engine == ENGINES[3] && preview_scaling()).then(|| Scaling {
            source: info,
            pid: request.arke_pid,
            device: device.clone(),
            pending: Cell::new(None),
        });
        let info = if scaling.is_some() {
            info.fit(request.max_width, request.max_height)
        } else {
            info
        };
        let (upload, ring, bytes, handles) = Self::targets(&device, request.arke_pid, info)?;
        decoder.output(info.width, info.height);
        let opened = Opened {
            width: info.width,
            height: info.height,
            duration: info.duration,
            has_audio: info.audio,
            handles,
            adapter_luid,
        };
        Ok((
            Self {
                decoder,
                scaling,
                context,
                upload,
                ring,
                bytes,
                pitch: info.width * 4,
                next: 0,
                playing: Cell::new(false),
                ended: Cell::new(false),
                previous: false,
                error: None,
                _com: com,
            },
            opened,
        ))
    }
    fn targets(
        device: &ID3D11Device,
        pid: u32,
        info: Info,
    ) -> Result<(ID3D11Texture2D, Vec<Slot>, Vec<u8>, Vec<u64>), VideoError> {
        let bytes = vec![0; info.bytes().map_err(VideoError::Media)?];
        use windows::Win32::Graphics::Direct3D11::{D3D11_CPU_ACCESS_WRITE, D3D11_USAGE_STAGING};
        // Keep a bounded upload buffer instead of letting UpdateSubresource
        // queue another full-size CPU copy for every decoded frame.
        let desc = D3D11_TEXTURE2D_DESC {
            Width: info.width,
            Height: info.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let mut upload = None;
        // SAFETY: descriptor and out pointer are valid throughout the call.
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut upload)) }
            .map_err(adapter("video upload"))?;
        let upload = upload.ok_or_else(|| VideoError::Adapter("no upload texture".into()))?;
        let mut ring = vec![];
        let handles = shared_ring(device, pid, info.width, info.height, &mut ring)?;
        Ok((upload, ring, bytes, handles))
    }
    fn resize(&mut self) -> Option<PlayerEvent> {
        let scale = self.scaling.as_ref()?;
        let (w, h) = scale.pending.take()?;
        let info = scale.source.fit(w, h);
        if info.width * 4 == self.pitch
            && info.height as usize == self.bytes.len() / self.pitch as usize
        {
            return None;
        }
        let (upload, ring, bytes, handles) = match Self::targets(&scale.device, scale.pid, info) {
            Ok(t) => t,
            Err(e) => {
                log::warn!("video resize: {e}");
                return None;
            }
        };
        self.decoder.output(info.width, info.height);
        self.upload = upload;
        self.ring = ring;
        self.bytes = bytes;
        self.pitch = info.width * 4;
        self.next = 0;
        Some(PlayerEvent::Resized {
            width: info.width,
            height: info.height,
            handles,
        })
    }
    fn upload(&self, slot: &Slot) -> ResultOf<()> {
        use windows::Win32::Graphics::Direct3D11::{D3D11_MAP_WRITE, D3D11_MAPPED_SUBRESOURCE};
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: this single staging texture belongs to the host thread.
        // Map waits for the previous GPU copy before reusing its backing store.
        unsafe {
            self.context
                .Map(&self.upload, 0, D3D11_MAP_WRITE, 0, Some(&mut map))
        }
        .map_err(|e| e.to_string())?;
        let valid = !map.pData.is_null() && map.RowPitch >= self.pitch;
        if valid {
            for (i, row) in self.bytes.chunks_exact(self.pitch as usize).enumerate() {
                // SAFETY: mapped texture and source have the same height. Each
                // destination row has RowPitch bytes, including driver padding.
                let dst = unsafe { map.pData.cast::<u8>().add(i * map.RowPitch as usize) };
                // SAFETY: the buffer is distinct from the texture. The stride
                // check above guarantees space for this row.
                unsafe { std::ptr::copy_nonoverlapping(row.as_ptr(), dst, row.len()) };
            }
        }
        // SAFETY: a successful map above requires exactly one unmap.
        unsafe { self.context.Unmap(&self.upload, 0) };
        if !valid {
            return Err("video upload stride".into());
        }
        // SAFETY: both textures share geometry and format. tick holds the slot lock.
        unsafe { self.context.CopyResource(&slot.texture, &self.upload) };
        // SAFETY: issue queued commands on the host's own D3D context.
        unsafe { self.context.Flush() };
        Ok(())
    }
    fn tick(&mut self) -> Option<(usize, f64)> {
        let slot = &self.ring[self.next];
        if !acquire(&slot.mutex, 0) {
            return None;
        }
        let frame = match self.decoder.pixels(&mut self.bytes) {
            Ok(true) => self.upload(slot).map(|()| true),
            other => other,
        };
        // SAFETY: release the slot acquired above, also on a skipped frame.
        let _ = unsafe { slot.mutex.ReleaseSync(0) };
        match frame {
            Ok(true) => {
                let index = self.next;
                self.next = (index + 1) % RING;
                Some((index, self.decoder.position()))
            }
            Err(e) => {
                self.error = Some(e);
                None
            }
            Ok(false) => None,
        }
    }
    fn events(&mut self) -> Vec<PlayerEvent> {
        if let Some(e) = self.error.take() {
            return vec![PlayerEvent::Error(e)];
        }
        if let Some(event) = self.resize() {
            return vec![event];
        }
        match self.decoder.ended() {
            Ok(true) if !self.ended.replace(true) => {
                self.playing.set(false);
                self.previous = false;
                return vec![PlayerEvent::Ended];
            }
            Err(e) => return vec![PlayerEvent::Error(e)],
            _ => {}
        }
        if self.previous == self.playing.get() {
            return vec![];
        }
        self.previous = self.playing.get();
        vec![if self.previous {
            PlayerEvent::Playing
        } else {
            PlayerEvent::Paused
        }]
    }
}
/// Same interface as the native player for the host protocol.
pub struct LabsPlayer(Backend);
enum Backend {
    Native(super::Player),
    Other(Box<External>),
}
macro_rules! forward {
    ($name:ident,$arg:ident:$ty:ty) => {
        #[doc = concat!("Forward ", stringify!($name), " to the selected engine.")]
        pub fn $name(&self, $arg: $ty) {
            match &self.0 {
                Backend::Native(p) => p.$name($arg),
                Backend::Other(p) => p.decoder.$name($arg),
            }
        }
    };
}
impl LabsPlayer {
    /// Coalesce viewport changes before the next host tick.
    pub fn viewport(&self, width: u32, height: u32) {
        if let Backend::Other(p) = &self.0
            && let Some(scale) = &p.scaling
        {
            scale.pending.set(Some((width, height)));
        }
    }
    /// Open a file using the current Labs selection.
    pub fn open(r: &OpenRequest<'_>) -> Result<(Self, Opened), VideoError> {
        let name = selected();
        let ext = r
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name == ENGINES[0]
            || !matches!(
                ext.as_str(),
                "mp4"
                    | "mkv"
                    | "mov"
                    | "webm"
                    | "avi"
                    | "m4v"
                    | "mpg"
                    | "mpeg"
                    | "ts"
                    | "mts"
                    | "m2ts"
                    | "wmv"
                    | "flv"
            )
        {
            return super::Player::open(r).map(|(p, o)| (Self(Backend::Native(p)), o));
        }
        match External::open(r, name) {
            Err(VideoError::Media(e)) if name == ENGINES[3] && e == de265::OTHER => {
                // A non-HEVC video uses a fixed-size native ring. Do not
                // constrain it to the hover viewport when it can go fullscreen.
                let reduced = preview_scaling();
                let native = OpenRequest {
                    max_width: if reduced { 8192 } else { r.max_width },
                    max_height: if reduced { 8192 } else { r.max_height },
                    ..*r
                };
                super::Player::open(&native).map(|(p, o)| (Self(Backend::Native(p)), o))
            }
            result => result.map(|(p, o)| (Self(Backend::Other(Box::new(p))), o)),
        }
    }
    /// Start or resume playback.
    pub fn play(&self) {
        match &self.0 {
            Backend::Native(p) => p.play(),
            Backend::Other(p) => {
                if p.ended.replace(false) {
                    p.decoder.seek(0.)
                }
                p.decoder.play();
                p.playing.set(true);
            }
        }
    }
    /// Suspend playback.
    pub fn pause(&self) {
        match &self.0 {
            Backend::Native(p) => p.pause(),
            Backend::Other(p) => {
                p.decoder.pause();
                p.playing.set(false);
            }
        }
    }
    /// Seek in seconds.
    pub fn seek(&self, s: f64) {
        match &self.0 {
            Backend::Native(p) => p.seek(s),
            Backend::Other(p) => {
                p.ended.set(false);
                p.decoder.seek(s);
            }
        }
    }
    forward!(set_volume,v:f64);
    forward!(set_muted,v:bool);
    forward!(rate,v:f64);
    forward!(frame,v:bool);
    /// Current position in seconds.
    pub fn position(&self) -> f64 {
        match &self.0 {
            Backend::Native(p) => p.position(),
            Backend::Other(p) => p.decoder.position(),
        }
    }
    /// Whether playback is active.
    pub fn playing(&self) -> bool {
        match &self.0 {
            Backend::Native(p) => p.playing(),
            Backend::Other(p) => p.playing.get(),
        }
    }
    /// Drain pending state changes.
    pub fn events(&mut self) -> Vec<PlayerEvent> {
        match &mut self.0 {
            Backend::Native(p) => p.events(),
            Backend::Other(p) => p.events(),
        }
    }
    /// Publish a frame when ready.
    pub fn tick(&mut self) -> Option<(usize, f64)> {
        match &mut self.0 {
            Backend::Native(p) => p.tick(),
            Backend::Other(p) => p.tick(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Info;
    #[test]
    fn viewport_preserves_aspect_and_restores_original_size() {
        let source = Info {
            width: 3840,
            height: 2160,
            duration: None,
            audio: false,
        };
        for (w, h, expected) in [
            (640, 480, (640, 360)),
            (800, 360, (640, 360)),
            (0, 0, (3840, 2160)),
            (5000, 5000, (3840, 2160)),
            (1, 1, (1, 1)),
        ] {
            let out = source.fit(w, h);
            assert_eq!((out.width, out.height), expected);
        }
        let portrait = Info {
            width: 1080,
            height: 1920,
            ..source
        }
        .fit(640, 640);
        assert_eq!((portrait.width, portrait.height), (360, 640));
    }
}
