// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use crate::settings::{Accent, Material, TabDoubleClick, TabLayout};
use std::collections::HashSet;

/// Optional read-only interoperability check against a local settings file.
#[test]
#[ignore = "requires FLUTTO_SHARE_FIXTURE"]
fn share_code_local_fixture() {
    let path = std::env::var_os("FLUTTO_SHARE_FIXTURE").unwrap();
    let s = crate::settings::decode(&std::fs::read(path).unwrap()).unwrap();
    for scope in Scope::LIST {
        let code = generate(&s, scope).unwrap();
        let mut dst = Settings::default();
        let plan = Plan::review(&code, &dst).unwrap();
        plan.apply(&mut dst, false).unwrap();
        assert!(scope.read(&s, EXTENSIONS).unwrap() == scope.read(&dst, EXTENSIONS).unwrap());
        let temp = tempfile::tempdir().unwrap();
        let output = temp.path().join("settings.json");
        crate::settings::save(&output, &dst).unwrap();
        let reread = crate::settings::load(&output).unwrap();
        assert!(scope.read(&s, EXTENSIONS).unwrap() == scope.read(&reread, EXTENSIONS).unwrap());
        eprintln!("{scope:?}: {} chars", code.len());
    }
}

fn sample() -> Settings {
    Settings {
        accent: Accent::Color(0x112233),
        hover_grid: 2,
        material: Material::Acrylic,
        multi_row_tabs: true,
        tab_minimum: 85,
        top_tab_width: Some(95),
        tab_layout: TabLayout::Horizontal,
        rating_plugin: Some(true),
        hover_delay_ms: 350,
        double_click_closes_tab: TabDoubleClick::Pin,
        ..Settings::default()
    }
}

#[test]
fn rank_zero_and_default_settings_are_valid() {
    let shortest = compact::encode(Version::Base, Vec::new()).unwrap();
    assert_eq!(shortest, "bJ85");
    // Valid checksums, unknown codec versions 7 and 15.
    for code in ["cf51", "ejTL"] {
        assert!(compact::decode(code).is_err());
    }
    assert!(compact::decode(&shortest).unwrap().1.is_empty());
    let stock = Settings::default();
    for scope in Scope::LIST {
        let code = generate(&stock, scope).unwrap();
        let plan = Plan::review(&code, &stock).unwrap();
        assert_eq!(plan.scope, scope);
        assert!(plan.changed().next().is_none());
    }
}

#[test]
fn bounded_malformed_records_do_not_panic() {
    let mut seed = 17u32;
    for n in 0..256 {
        let mut bits = Vec::new();
        for _ in 0..n {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            bits.push(seed >> 31 != 0);
        }
        bits.push(true);
        let c = compact::encode(Version::Base, bits.clone()).unwrap();
        let (version, decoded) = compact::decode(&c).unwrap();
        assert_eq!(version, Version::Base);
        assert_eq!(decoded, bits);
        let _ = Plan::review(&c, &Settings::default());
        let extended = compact::encode(Version::Extended, bits).unwrap();
        let _ = Plan::review_with(&extended, &Settings::default(), schema::EXAMPLE);
    }
}

#[test]
fn scope_and_undo_are_limited_to_the_reviewed_fields() {
    let source = sample();
    assert_eq!(
        Scope::LIST.map(|s| s.fields().count()),
        [139, 65, 34, 31, 9]
    );
    assert_eq!(
        FIELDS.iter().map(|f| f.name).collect::<HashSet<_>>().len(),
        139
    );
    assert_eq!(
        FIELDS
            .iter()
            .map(|f| (f.block, f.pos))
            .collect::<HashSet<_>>()
            .len(),
        139
    );
    for scope in Scope::LIST {
        let code = generate(&source, scope).unwrap();
        assert!(code.bytes().all(|x| x.is_ascii_alphanumeric()));
        let mut dest = Settings {
            external_copy: "local-only".into(),
            show_hidden: true,
            ..Settings::default()
        };
        assert_eq!(
            generate(&dest, scope).unwrap(),
            generate(&Settings::default(), scope).unwrap()
        );
        let old = dest.clone();
        let plan = Plan::review(&code, &dest).unwrap();
        assert_eq!(plan.scope, scope);
        assert!(plan.changed().count() > 0);
        plan.apply(&mut dest, false).unwrap();
        assert_eq!(
            scope.read(&dest, EXTENSIONS).unwrap(),
            scope.read(&source, EXTENSIONS).unwrap()
        );
        for other in Scope::LIST.into_iter().skip(1) {
            if scope != Scope::All && scope != other {
                assert_eq!(
                    other.read(&dest, EXTENSIONS).unwrap(),
                    other.read(&old, EXTENSIONS).unwrap()
                );
            }
        }
        assert!(dest.show_hidden && dest.external_copy == "local-only");
        assert_eq!(Plan::review(&code, &dest).unwrap().changed().count(), 0);
        dest.external_copy = "new".into();
        plan.apply(&mut dest, true).unwrap();
        assert!(
            dest == Settings {
                external_copy: "new".into(),
                ..old
            }
        );
    }
}

#[test]
fn reads_independent_v5_vectors() {
    // Generated by the independent Python codec, including all four predictors.
    let source = sample();
    for (scope, c) in Scope::LIST.into_iter().zip([
        "cqZit4VmP4KSc9XvKf5Bn2s",
        "iQ3exvzITRoY",
        "qZ2VR07i",
        "tanDE4lXXp",
        "iUQke",
    ]) {
        let plan = Plan::review(c, &Settings::default()).unwrap();
        assert_eq!(plan.scope, scope);
        assert_eq!(plan.after, scope.read(&source, &[]).unwrap());
    }
    for c in [
        "czpqGYCfaK7bsaWcRznsa2qwVY",
        "fmJe94lweLAzdwKAiTryYKkna",
        "c8C8DwHjltKtF7TLxatSqCZ6L2",
        "bWVKgnCXC6n8RTXZMphiO256zbUb0",
    ] {
        assert_eq!(
            Plan::review(c, &Settings::default()).unwrap().after,
            Scope::All.read(&source, &[]).unwrap()
        );
    }
    for (c, glass, art) in [
        ("gR6xf1", true, 3),
        ("jLz38", false, 2),
        ("nC4n9X", false, 1),
    ] {
        let mut st = Settings::default();
        Plan::review(c, &st).unwrap().apply(&mut st, false).unwrap();
        assert_eq!((st.frosted_glass, st.tile_art), (glass, art));
        assert_eq!(generate_with(&st, Scope::All, &[]).unwrap(), c);
    }
}

#[test]
fn rejects_corruption_and_stale_review_without_partial_writes() {
    let mut dest = Settings::default();
    let c = generate(&sample(), Scope::All).unwrap();
    for i in 0..c.len() {
        let mut bad = c.clone();
        bad.replace_range(i..=i, if &c[i..=i] == "Z" { "Y" } else { "Z" });
        assert!(Plan::review(&bad, &dest).is_err());
        assert!(Plan::review(&c[..i], &dest).is_err());
    }
    for bad in [
        "",
        "●",
        "a",
        "-",
        "ABC DEF",
        &"z".repeat(257),
        &format!("a{c}"),
    ] {
        assert!(Plan::review(bad, &dest).is_err());
    }
    let plan = Plan::review(&c, &dest).unwrap();
    dest.rating_plugin = Some(false);
    let old = dest.clone();
    assert!(plan.apply(&mut dest, false).is_err());
    assert!(dest == old);
}

#[test]
fn round_trip_scattered_and_clustered_changes() {
    let mut s = Settings::default();
    let mut seed = 1337u32;
    for f in FIELDS {
        if matches!(f.domain, schema::Domain::Bool) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (f.set)(&mut s, Value::Bool(seed > u32::MAX / 2)).unwrap();
        }
    }
    s.hover_disabled_types = 127;
    s.thumb_start = 6;
    s.title_highlight.color = 0xff00ab;
    s.tab_parent_width = 73;
    s.tile_size_px = 32;
    s.hover_media_width = 1111;
    s.folder_menu_width = 600;
    s.folder_menu_max_width = 1099;
    s.top_tab_width = Some(83);
    s.tab_minimum = 85;
    s.rating_plugin = Some(false);
    for scope in Scope::LIST {
        let c = generate(&s, scope).unwrap();
        let plan = Plan::review(&c, &Settings::default()).unwrap();
        assert_eq!(plan.after, scope.read(&s, EXTENSIONS).unwrap());
    }
}

// A release must never reinterpret a published slot. Keep the v5 fingerprint
// fixed; append one fingerprint per new ID, without rewriting earlier ones.
#[test]
fn wire_schema_is_append_only() {
    use sha2::{Digest, Sha256};
    fn fingerprint(fields: &[Field]) -> String {
        let mut hash = Sha256::new();
        for f in fields {
            hash.update(format!(
                "{:?}, {}, {}, {}, {}, {:?}\n",
                f.scope,
                f.block,
                f.pos,
                f.name,
                (f.base)(),
                f.domain
            ));
        }
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
    assert_eq!(
        fingerprint(FIELDS),
        "ea20ae28bfa69037bf8618a68d099109669632c5d719a47e5c79f9568403560f"
    );
    let frozen: &[&str] = &["d54221363735c2fec137d917e119ec996dcf7ec49a9577418608b6ddfbf15731"];
    let fingerprints: Vec<_> = EXTENSIONS
        .iter()
        .map(|f| fingerprint(std::slice::from_ref(f)))
        .collect();
    assert_eq!(fingerprints, frozen, "append a fingerprint for each new ID");
    for f in EXTENSIONS {
        let mut scratch = Settings::default();
        let base = (f.base)();
        assert!(f.valid(&base));
        (f.set)(&mut scratch, base.clone()).unwrap();
        assert_eq!((f.get)(&scratch).unwrap(), base, "{}", f.name);
    }
}

#[test]
fn active_tab_strength_shares_with_tabs_and_preserves_legacy_values() {
    for scope in [Scope::All, Scope::Tabs] {
        for value in [0, 75, 100] {
            let source = Settings {
                active_tab_strength: value,
                ..Settings::default()
            };
            let mut dest = Settings {
                active_tab_strength: 42,
                ..Settings::default()
            };
            let old = generate_with(&source, scope, &[]).unwrap();
            Plan::review(&old, &dest)
                .unwrap()
                .apply(&mut dest, false)
                .unwrap();
            assert_eq!(dest.active_tab_strength, 42);
            let plan = Plan::review(&generate(&source, scope).unwrap(), &dest).unwrap();
            plan.apply(&mut dest, false).unwrap();
            assert_eq!(dest.active_tab_strength, value);
            plan.apply(&mut dest, true).unwrap();
            assert_eq!(dest.active_tab_strength, 42);
        }
    }
}

#[test]
fn old_codes_leave_later_fields_untouched_through_apply_and_undo() {
    let next = schema::EXAMPLE;
    let mut dst = Settings {
        show_extensions: false,
        video_volume: 22,
        video_muted: true,
        ..Settings::default()
    };
    // Independent v5 fixture, even when a v6 catalog is present.
    let legacy = Plan::review_with("cqZit4VmP4KSc9XvKf5Bn2s", &dst, next).unwrap();
    assert_eq!(legacy.after.len(), 139);
    legacy.apply(&mut dst, false).unwrap();
    assert_eq!(
        Scope::All.read(&dst, &[]).unwrap(),
        Scope::All.read(&sample(), &[]).unwrap()
    );
    assert_eq!(
        (dst.show_extensions, dst.video_volume, dst.video_muted),
        (false, 22, true)
    );
    legacy.apply(&mut dst, true).unwrap();

    // Early v6 shared two fields at their wire defaults. The third field was
    // introduced later; even edits made between review/apply/undo must survive.
    let mut source = sample();
    source.show_extensions = true;
    source.video_volume = 75;
    source.video_muted = false;
    let early = generate_with(&source, Scope::All, &next[..2]).unwrap();
    assert_eq!(compact::decode(&early).unwrap().0, Version::Extended);
    assert!(Plan::review_with(&early, &dst, &next[..1]).is_err());
    let plan = Plan::review_with(&early, &dst, next).unwrap();
    assert_eq!(plan.after.len(), 141);
    assert!(plan.changed().any(|(_, name)| name == "video_volume"));
    assert!(!plan.changed().any(|(_, name)| name == "video_muted"));
    plan.apply(&mut dst, false).unwrap();
    assert!(dst.video_muted);
    plan.apply(&mut dst, true).unwrap();
    dst.video_muted = false;
    plan.apply(&mut dst, false).unwrap();
    assert_eq!(
        (dst.show_extensions, dst.video_volume, dst.video_muted),
        (true, 75, false)
    );
    dst.video_muted = true;
    plan.apply(&mut dst, true).unwrap();
    assert_eq!(
        (dst.show_extensions, dst.video_volume, dst.video_muted),
        (false, 22, true)
    );
}

#[test]
fn extensions_are_scoped_and_unknown_ids_fail_before_apply() {
    let all = schema::EXAMPLE;
    let mut source = sample();
    source.show_extensions = false;
    source.video_volume = 19;
    source.video_muted = true;
    for scope in Scope::LIST {
        let mut dest = Settings::default();
        let code = generate_with(&source, scope, all).unwrap();
        let plan = Plan::review_with(&code, &dest, all).unwrap();
        assert_eq!(plan.after, scope.read(&source, all).unwrap());
        plan.apply(&mut dest, false).unwrap();
        assert_eq!(scope.read(&dest, all).unwrap(), plan.after);
        plan.apply(&mut dest, true).unwrap();
        assert!(dest == Settings::default());
        match scope {
            Scope::Preview | Scope::All => {
                assert!(Plan::review_with(&code, &dest, &all[..2]).is_err());
                assert!(Plan::review_with(&code, &dest, &[]).is_err());
                dest.video_volume = 43;
                let current = dest.clone();
                assert!(plan.apply(&mut dest, false).is_err());
                assert!(dest == current);
            }
            Scope::Display => {
                assert_eq!(code, generate_with(&source, scope, &all[..1]).unwrap());
                assert!(Plan::review_with(&code, &dest, &all[..1]).is_ok());
            }
            Scope::Tabs | Scope::Operations => {
                assert_eq!(code, generate_with(&source, scope, &[]).unwrap());
            }
        }
    }
    source.video_volume = 101;
    assert!(generate_with(&source, Scope::Preview, all).is_err());
    assert!(compact::encode(Version::Extended, vec![true; 1600]).is_err());
}

#[test]
fn shared_settings_never_carry_windows_or_portable_switches() {
    let mut sender = Settings {
        keep_running: true, tray_icon: true, open_folders_in_arke: true,
        win_e_opens_arke: true, autostart: true, start_menu: true, jump_explorer: true,
        background_transparent: true, background_tolerance: 60, background_edges: false,
        background_image: Some("local-picture.png".into()),
        ..Settings::default()
    };
    let mut receiver = Settings {
        keep_running: false, tray_icon: false, open_folders_in_arke: false,
        win_e_opens_arke: false, autostart: false, start_menu: false, jump_explorer: false,
        ..Settings::default()
    };
    crate::plugins::PICKER.set(&mut sender, true);
    crate::plugins::PICKER.set(&mut receiver, false);
    for scope in Scope::LIST {
        assert_eq!(generate(&sender, scope).unwrap(), generate(&receiver, scope).unwrap());
    }
    sender.show_top_pin = !receiver.show_top_pin;
    let code = generate(&sender, Scope::All).unwrap();
    Plan::review(&code, &receiver).unwrap().apply(&mut receiver, false).unwrap();
    assert_eq!(sender.show_top_pin, receiver.show_top_pin);
    assert!(!receiver.background_transparent && receiver.background_edges);
    assert_eq!(receiver.background_tolerance, 12);
    assert!(receiver.background_image.is_none());
    assert!(!receiver.keep_running && !receiver.tray_icon && !receiver.autostart
        && !receiver.start_menu && !receiver.jump_explorer && !receiver.win_e_opens_arke
        && !receiver.open_folders_in_arke && !crate::plugins::PICKER.enabled(&receiver));
}
