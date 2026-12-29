// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A video's or audio file's details (#574) from the Windows property system, as File Explorer's
//! Details pane shows them: frame size, length, bitrate and frame rate.
//!
//! The property system loads the property handler registered for the file type, which may be a
//! third party's, and media parsers can hang or crash on a damaged file: Arke calls this only in
//! its thumbnail host process (`thumb_host.rs`), like video thumbnails.

use std::path::Path;

use arke_core::media_info::MediaDetails;
use arke_core::wide;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_Audio_EncodingBitrate, PKEY_Media_Duration, PKEY_Video_EncodingBitrate,
    PKEY_Video_FrameHeight, PKEY_Video_FrameRate, PKEY_Video_FrameWidth, PKEY_Video_Orientation,
    PKEY_Video_TotalBitrate,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::UI::Shell::PropertiesSystem::{
    GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName,
};
use windows::core::PCWSTR;

use crate::windows::fileops::Com;

/// The details Windows has for the file at `path`; `None` when it has none (not a media file, no
/// property handler, or one that failed).
pub fn media_details(path: &Path) -> Option<MediaDetails> {
    let _com = Com::init().ok()?;
    let w = wide(path.as_os_str());
    // SAFETY: COM is initialized on this thread; w is NUL-terminated and outlives the call.
    let store: IPropertyStore =
        unsafe { SHGetPropertyStoreFromParsingName(PCWSTR(w.as_ptr()), None, GPS_DEFAULT) }.ok()?;
    let read = |key: PROPERTYKEY| -> Option<PROPVARIANT> {
        // SAFETY: a COM call on the store made above; key outlives it.
        unsafe { store.GetValue(&raw const key) }.ok()
    };
    let small = |key: PROPERTYKEY| {
        read(key)
            .and_then(|value| u32::try_from(&value).ok())
            .unwrap_or(0)
    };
    let duration = read(PKEY_Media_Duration)
        .and_then(|value| u64::try_from(&value).ok())
        .unwrap_or(0);
    // A video's total (picture and sound) first, else its picture's; an audio file's encoding.
    let bitrate = [
        PKEY_Video_TotalBitrate,
        PKEY_Video_EncodingBitrate,
        PKEY_Audio_EncodingBitrate,
    ]
    .into_iter()
    .map(&small)
    .find(|&rate| rate > 0)
    .unwrap_or(0);
    // From the store opened above, like the others: the handler read the file once, so this is
    // no more I/O.
    let details = MediaDetails::from_raw(
        small(PKEY_Video_FrameWidth),
        small(PKEY_Video_FrameHeight),
        duration,
        bitrate,
        small(PKEY_Video_FrameRate),
    );
    #[cfg(feature = "labs")]
    let details = {
        use windows::Win32::Storage::EnhancedStorage::PKEY_Video_Compression;
        let mut info = details;
        info.codec = read(PKEY_Video_Compression).and_then(|v| fourcc(&v.to_string()));
        // Some property handlers only expose duration, notably for WebM.
        // Inspect the native stream type in this isolated host, never decode frames.
        if (info.codec.is_none() || info.resolution().is_none() || info.duration_ms.is_none())
            && path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                [
                    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "ts", "m2ts",
                ]
                .iter()
                .any(|ext| s.eq_ignore_ascii_case(ext))
            })
        {
            let _ = native_video(&w, &mut info);
        }
        info
    };
    // The frame size is the stored one; `System.Video.Orientation` (0, 90, 180 or 270 degrees)
    // says how the player turns it, so a video filmed upright has the size one sees.
    let details = details.turned(i64::from(small(PKEY_Video_Orientation)));
    (!details.is_empty()).then_some(details)
}

#[cfg(feature = "labs")]
fn fourcc(s: &str) -> Option<u32> {
    let s = s.trim().trim_matches(['{', '}']);
    let code = if s.len() == 36
        && s.get(8..)?
            .eq_ignore_ascii_case("-0000-0010-8000-00AA00389B71")
    {
        u32::from_str_radix(s.get(..8)?, 16).ok()?
    } else {
        u32::from_le_bytes(s.as_bytes().try_into().ok()?)
    };
    code.to_le_bytes()
        .iter()
        .all(u8::is_ascii_graphic)
        .then_some(code)
}

#[cfg(feature = "labs")]
fn native_video(path: &[u16], info: &mut MediaDetails) -> windows::core::Result<()> {
    use windows::Win32::Media::MediaFoundation::{
        MF_MT_FRAME_SIZE, MF_MT_SUBTYPE, MF_PD_DURATION, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        MF_SOURCE_READER_MEDIASOURCE, MF_VERSION, MFCreateSourceReaderFromURL, MFSTARTUP_LITE,
        MFShutdown, MFStartup,
    };
    struct Session;
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: balances the successful MFStartup below after releasing the reader.
            let _ = unsafe { MFShutdown() };
        }
    }
    // SAFETY: COM is initialized by the caller. Session balances MFStartup.
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }?;
    let _session = Session;
    // SAFETY: path is NUL-terminated and borrowed during construction.
    let reader = unsafe { MFCreateSourceReaderFromURL(PCWSTR(path.as_ptr()), None) }?;
    // SAFETY: the reader remains live. Request the first native video stream.
    let media =
        unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0) }?;
    if info.codec.is_none()
        // SAFETY: the attribute key and media type outlive this call.
        && let Ok(id) = unsafe { media.GetGUID(&MF_MT_SUBTYPE) }
    {
        info.codec = fourcc(&format!("{id:?}"));
    }
    if info.resolution().is_none()
            // SAFETY: frame size is a UINT64 attribute of the native media type.
            && let Ok(size) = unsafe { media.GetUINT64(&MF_MT_FRAME_SIZE) }
    {
        let (w, h) = ((size >> 32) as u32, size as u32);
        if w > 0 && h > 0 {
            info.width = Some(w);
            info.height = Some(h);
        }
    }
    if info.duration_ms.is_none()
            // SAFETY: query duration at source scope on the same reader.
            && let Ok(value) = unsafe { reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) }
            && let Ok(ticks) = u64::try_from(&value)
            && ticks > 0
    {
        info.duration_ms = Some(ticks / 10000);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "labs")]
    #[test]
    fn labs_real_media_samples() {
        let Some(folder) = std::env::var_os("FLUTTO_MEDIA_TEST_DIR") else {
            return;
        };
        for (file, w, h, code) in [
            ("avc.mp4", 320, 180, b"H264"),
            ("hevc.mp4", 144, 256, b"HEVC"),
            ("vp9.webm", 128, 128, b"VP90"),
        ] {
            let info = media_details(&Path::new(&folder).join(file)).unwrap();
            assert_eq!(info.resolution(), Some((w, h)), "{file}: {info:?}");
            assert_eq!(
                info.codec,
                Some(u32::from_le_bytes(*code)),
                "{file}: {info:?}"
            );
            assert_eq!(info.duration_ms, Some(2000), "{file}: {info:?}");
        }
    }
    use super::*;

    /// A file that isn't media has nothing to say; one that doesn't exist neither.
    #[test]
    fn files_that_are_not_media_have_no_details() {
        let windir = std::env::var("windir").unwrap_or_else(|_| r"C:\Windows".into());
        assert_eq!(
            media_details(&Path::new(&windir).join(r"System32\notepad.exe")),
            None
        );
        assert_eq!(media_details(Path::new(r"C:\no\such\clip.mp4")), None);
    }

    /// A short WAV that Windows ships, when it is there: its length is known.
    #[test]
    fn a_system_sound_has_a_length() {
        let windir = std::env::var("windir").unwrap_or_else(|_| r"C:\Windows".into());
        let wav = Path::new(&windir).join(r"Media\Windows Ding.wav");
        if !wav.exists() {
            return;
        }
        let details = media_details(&wav).expect("details of a WAV");
        assert!(details.duration_ms.is_some_and(|ms| ms > 0), "{details:?}");
        assert_eq!(details.resolution(), None);
    }
}
