// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Windows product identity. Keep Cargo crate names and persisted settings keys upstream-compatible.
/// Full product name for About and Windows version information.
pub const PRODUCT_NAME: &str = "FOLA";
/// Short display and profile directory name.
pub const NAME: &str = "FOLA";
/// Command name without extension.
pub const STEM: &str = "fola";
/// Windows executable file.
pub const EXE: &str = "fola.exe";
/// Shell AppUserModelID base.
pub const APP_ID: &str = "FOLA.FileManager";
/// Main GPUI window class.
pub const WINDOW_CLASS: &str = "FolaWindow";
/// Service Control Manager name.
pub const INDEX_SERVICE: &str = "FolaIndex";
/// Search service binary.
pub const INDEX_EXE: &str = "fola-indexd.exe";
/// Search service endpoint.
pub const INDEX_PIPE: &str = r"\\.\pipe\fola-indexd";
/// Current diagnostic log.
pub const LOG: &str = "fola.log";
/// Folder handler COM class.
pub const FOLDER_CLASS: &str = "{BE3DEED0-FD64-434B-A3A1-408666EFED13}";
/// Portable device AutoPlay COM class.
pub const DEVICE_CLASS: &str = "{BE4752B0-FB2D-44D7-991B-FD93EADFAED4}";

/// Convert the canonical registry spelling to the value used by Windows GUID::from_u128.
pub const fn class_value(class: &str) -> u128 {
    let bytes = class.as_bytes();
    assert!(bytes.len() == 38 && bytes[0] == b'{' && bytes[37] == b'}');
    let mut i = 1;
    let mut value = 0u128;
    while i < 37 {
        let c = bytes[i];
        if i == 9 || i == 14 || i == 19 || i == 24 {
            assert!(c == b'-');
        } else {
            let digit = match c {
                b'0'..=b'9' => c - b'0',
                b'A'..=b'F' => c - b'A' + 10,
                _ => panic!("invalid COM class"),
            };
            value = (value << 4) | digit as u128;
        }
        i += 1;
    }
    value
}
