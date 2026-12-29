// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Windows product identity. Keep Cargo crate names and persisted settings keys upstream-compatible.
/// Full product name for About and Windows version information.
pub const PRODUCT_NAME: &str = "Flutto Filer";
/// Short display and profile directory name.
pub const NAME: &str = "Flutto";
/// Command name without extension.
pub const STEM: &str = "flutto";
/// Windows executable file.
pub const EXE: &str = "flutto.exe";
/// Shell AppUserModelID base.
pub const APP_ID: &str = "Flutto.FileManager";
/// Main GPUI window class.
pub const WINDOW_CLASS: &str = "FluttoWindow";
/// Service Control Manager name.
pub const INDEX_SERVICE: &str = "FluttoIndex";
/// Search service binary.
pub const INDEX_EXE: &str = "flutto-indexd.exe";
/// Search service endpoint.
pub const INDEX_PIPE: &str = r"\\.\pipe\flutto-indexd";
/// Current diagnostic log.
pub const LOG: &str = "flutto.log";
/// Folder handler COM class.
pub const FOLDER_CLASS: &str = "{E9C972AD-AD36-47CB-9570-72C735C74F5B}";
/// Portable device AutoPlay COM class.
pub const DEVICE_CLASS: &str = "{B2ECA133-DC80-4A09-AA39-3C64DB406C93}";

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
