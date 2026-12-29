// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Run only in an isolated git archive of Flutto. No private keys written.
use std::fs;
fn main() {
    assert!(std::path::Path::new("../input/new.exe").is_file());
    assert!(!std::path::Path::new(".git").exists());
    let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    let other = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    fs::write(
        "crates/app/src/flutto_keys.rs",
        format!(
            "pub(crate) const KEYS: &[&str] = &[{:?}];\n",
            keys.pk.to_base64()
        ),
    )
    .unwrap();
    let data = fs::read("../input/new.exe").unwrap();
    let failure = fs::read("../input/failure.exe").unwrap();
    let name = "flutto-0.14.1-setup.exe";
    let notes = b"Flutto Sandbox - signed release notes";
    fs::write("../input/notes.md", notes).unwrap();
    for (file, key, bytes, asset, version) in [
        ("failure", &keys.sk, failure.as_slice(), name, "0.14.1"),
        ("good", &keys.sk, data.as_slice(), name, "0.14.1"),
        ("wrong-key", &other.sk, &data, name, "0.14.1"),
        ("wrong-version", &keys.sk, &data, name, "0.14.0"),
        ("wrong-name", &keys.sk, &data, "flutto-0.14.1.exe", "0.14.1"),
        (
            "notes",
            &keys.sk,
            notes.as_slice(),
            "flutto-0.14.1-notes.md",
            "0.14.1",
        ),
    ] {
        let sig = minisign::sign(
            None,
            key,
            bytes,
            Some(&format!("file:{asset} version:{version}")),
            None,
        )
        .unwrap();
        fs::write(format!("../input/{file}.minisig"), sig.to_string()).unwrap();
    }
}
