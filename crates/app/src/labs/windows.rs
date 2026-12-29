// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Property handlers run in a separate process. Ordinary listing and rating never open files.
pub(crate) mod batch;
use super::*;
use ::windows::{
    Win32::{
        Storage::EnhancedStorage::PKEY_Rating,
        System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
            StructuredStorage::PROPVARIANT,
        },
        UI::Shell::PropertiesSystem::{
            GPS_DEFAULT, GPS_READWRITE, IPropertyStore, SHGetPropertyStoreFromParsingName,
        },
    },
    core::PCWSTR,
};
use std::{
    io::Write,
    os::windows::process::CommandExt,
    process::{Command, ExitCode, Stdio},
};

fn stars(raw: u32) -> u8 {
    match raw {
        0 => 0,
        1..=12 => 1,
        13..=37 => 2,
        38..=62 => 3,
        63..=87 => 4,
        _ => 5,
    }
}
fn property(p: &Path, write: Option<u8>) -> Option<u8> {
    if !p.is_absolute() || !p.is_file() || p.is_symlink() {
        return None;
    }
    // SAFETY: COM lives on this thread for the entire lifetime of each local store.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: this guard only exists after successful initialization here.
            unsafe { CoUninitialize() };
        }
    }
    let _com = Apartment;
    let path = arke_core::wide(p.as_os_str());
    if let Some(n) = write {
        // SAFETY: path is NUL-terminated and the COM guard outlives the store.
        let store: IPropertyStore = unsafe {
            SHGetPropertyStoreFromParsingName(PCWSTR(path.as_ptr()), None, GPS_READWRITE)
        }
        .ok()?;
        let value = if n == 0 {
            PROPVARIANT::default()
        } else {
            PROPVARIANT::from(*[0u32, 1, 25, 50, 75, 99].get(n as usize)?)
        };
        // SAFETY: the rating key and initialized PROPVARIANT outlive this call.
        unsafe { store.SetValue(&PKEY_Rating, &raw const value) }.ok()?;
        // SAFETY: the store remains live on the same COM apartment.
        unsafe { store.Commit() }.ok()?;
    }
    // SAFETY: open a separate reader on this same apartment and path.
    let reader: IPropertyStore =
        unsafe { SHGetPropertyStoreFromParsingName(PCWSTR(path.as_ptr()), None, GPS_DEFAULT) }
            .ok()?;
    // SAFETY: this reader owns a live property store and the key is static.
    let v = unsafe { reader.GetValue(&PKEY_Rating) }.ok()?;
    // SAFETY: vt is the type tag of the initialized PROPVARIANT.
    let n = if unsafe { v.Anonymous.Anonymous.vt.0 } == 0 {
        0
    } else {
        stars(u32::try_from(&v).ok()?)
    };
    if write.is_some_and(|w| w != n) {
        return None;
    }
    Some(n)
}
pub(crate) fn helper() -> ExitCode {
    let Ok((path, write)) =
        serde_json::from_reader::<_, (PathBuf, Option<u8>)>(io::stdin().take(262144))
    else {
        return ExitCode::FAILURE;
    };
    property(&path, write).map_or(ExitCode::FAILURE, |n| ExitCode::from(40 + n))
}
fn invoke(path: &Path, write: Option<u8>) -> io::Result<u8> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--ratings-rating-host")
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let send = input.write_all(&serde_json::to_vec(&(path, write))?);
    drop(input);
    let code = child.wait()?.code().unwrap_or(-1);
    send?;
    if (40..=45).contains(&code) {
        Ok((code - 40) as u8)
    } else {
        Err(io::Error::other(t!("ratings.failed").into_owned()))
    }
}
// Expanding local ratings must not expand Windows metadata reads or writes.
pub(crate) fn can_sync(path: &Path) -> bool {
    view(|r| r.columns.iter().any(|c| c.id == "star-rating" &&
        c.supports(path, false) && c.script_supports_file(path)))
}

pub(crate) fn allowed() -> bool {
    view(|r| r.data.write)
}
pub(crate) fn enable(on: bool, cx: &mut App) {
    edit("windows", cx, move |data| {
        data.write = on;
        Ok(())
    })
}
pub(crate) fn sync(
    path: PathBuf,
    write: bool,
    tx: flume::Sender<crate::explorer::AppEvent>,
    cx: &mut App,
) {
    if busy() || !can_sync(&path) || write && !allowed() {
        return;
    }
    edit("windows/rating", cx, move |data| {
        let db = data.db.as_ref().ok_or_else(|| io::Error::other("Ratings disabled"))?;
        let local = db.read(&path)?;
        let result = invoke(&path, write.then_some(local)).inspect_err(|_| {
            let _ = tx.send(crate::explorer::AppEvent::Notice(Err(
                t!("ratings.failed").into_owned()
            )));
        })?;
        if !write {
            db.write(&[(path, result)], false)?;
        }
        Ok(())
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jpeg_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sample.jpg");
        image::RgbImage::new(16, 16).save(&p).unwrap();
        for n in [1, 2, 3, 4, 5, 0] {
            assert_eq!(property(&p, Some(n)), Some(n));
            assert_eq!(property(&p, None), Some(n));
            assert!(image::open(&p).is_ok());
        }
    }
}
