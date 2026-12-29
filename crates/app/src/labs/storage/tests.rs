// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
fn fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let plugin = tmp.path().join("plugins/star-rating");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(
        plugin.join("main.rhai"),
        include_str!("../../../../../labs/star-rating/main.rhai"),
    )
    .unwrap();
    tmp
}
#[test]
fn lazy_migration_reopen_and_disable() -> io::Result<()> {
    let tmp = fixture();
    let d = tmp.path();
    let dbfile = d.join("ratings.sqlite3");
    let mut data = Runtime::initial(d)?.data;
    assert!(data.db.is_none() && !dbfile.exists());
    let folder = d.join("source");
    let sub = folder.join("sub");
    let a = sub.join("same.jpg");
    let b = d.join("same.jpg");
    let nas = PathBuf::from(r"\\example.invalid\offline\same.jpg");
    let rows = [
        (folder.clone(), 4),
        (a.clone(), 5),
        (b.clone(), 1),
        (nas.clone(), 2),
    ];
    Arc::make_mut(&mut data)
        .values
        .insert(ID.into(), rows.clone().into_iter().collect());
    save(d, &data)?;
    let before = fs::read(d.join("data.json"))?;
    assert!(Runtime::initial(d)?.data.db.is_none() && !dbfile.exists());
    Arc::make_mut(&mut data).enabled.insert(ID.into());
    let mut data = Runtime::load(d, data)?.data;
    assert_eq!(before, fs::read(d.join("data.before-ratings-sqlite.json"))?);
    assert!(!data.values.contains_key(ID));
    let db = data.db.as_ref().unwrap();
    for (p, n) in &rows {
        assert_eq!(db.read(p)?, *n);
    }
    db.write(&[(b.clone(), 5)], true)?;
    assert_eq!(db.read(&b)?, 1);
    db.write(&[(b.clone(), 0)], false)?;
    let new = d.join("new");
    let batch = crate::workspace::Renames::new([(folder.as_path(), new.as_path())]);
    assert!(db.follow(&[folder], &batch)?);
    assert_eq!(db.read(&a)?, 0);
    assert_eq!(db.read(&new.join("sub").join("same.jpg"))?, 5);
    assert_eq!(db.read(&new)?, 4);
    Arc::make_mut(&mut data).enabled.remove(ID);
    let mut data = Runtime::load(d, data)?.data;
    assert!(data.db.is_none());
    save(d, &data)?;
    Arc::make_mut(&mut data).enabled.insert(ID.into());
    save(d, &data)?;
    let reopened = Runtime::initial(d)?;
    assert_eq!(reopened.data.db.as_ref().unwrap().read(&b)?, 0);
    assert_eq!(
        reopened
            .data
            .db
            .as_ref()
            .unwrap()
            .count
            .load(Ordering::Relaxed),
        3
    );
    drop(reopened);
    fs::rename(&dbfile, d.join("missing"))?;
    assert!(Runtime::initial(d).is_err() && !dbfile.exists());
    Ok(())
}
#[test]
fn invalid_migration_preserves_original_and_rolls_back() -> io::Result<()> {
    let tmp = fixture();
    let d = tmp.path();
    let mut data = Data::default();
    data.enabled.insert(ID.into());
    data.values.insert(
        ID.into(),
        [(d.join("a.jpg"), 3), (d.join("b.jpg"), 6)]
            .into_iter()
            .collect(),
    );
    save(d, &data)?;
    let before = fs::read(d.join("data.json"))?;
    assert!(Runtime::initial(d).is_err());
    assert_eq!(fs::read(d.join("data.json"))?, before);
    assert_eq!(
        Connection::open(&d.join("ratings.sqlite3"), false)?.count()?,
        0
    );
    Ok(())
}

#[gpui::test]
fn queue_and_async_folder_cache(cx: &mut gpui::TestAppContext) {
    let tmp = fixture();
    let _guard = TestProfile;
    mount(tmp.path());
    let path = tmp.path().join("test.jpg");
    let target = vec![(path.clone(), false)];
    cx.update(|cx| {
        install(cx);
        for n in [1, 5, 2, 0, 3] {
            assert!(select(generation(), 0, n, target.clone(), cx));
        }
    });
    cx.run_until_parked();
    assert!(!busy());
    let revision = revision();
    assert_eq!(menu(&target)[0].4, Some(0));
    cx.run_until_parked();
    assert!(super::super::revision() > revision);
    assert_eq!(menu(&target)[0].4, Some(3));
    let db = view(|r| r.data.db.as_ref().unwrap().clone());
    for reason in [crate::droppable::Reason::NoWindow, crate::droppable::Reason::MemoryShort] {
        let epoch = db.cache.lock().epoch;
        assert!(!db.cache.lock().folders.is_empty());
        cx.update(|cx| crate::droppable::drop_all(cx, reason));
        db.fill_at(tmp.path(), epoch).unwrap();
        assert!(db.cache.lock().folders.is_empty());
        assert_eq!(db.read(&path).unwrap(), 3);
        let _ = menu(&target);
        cx.run_until_parked();
        assert_eq!(menu(&target)[0].4, Some(3));
    }
    cx.update(|cx| toggle(ID.into(), false, cx));
    cx.run_until_parked();
    assert!(view(|r| r.data.db.is_none()));
    cx.update(|cx| toggle(ID.into(), true, cx));
    cx.run_until_parked();
    let _ = menu(&target);
    cx.run_until_parked();
    assert_eq!(menu(&target)[0].4, Some(3));
}

#[gpui::test]
fn native_rating_upgrade_keeps_profile_and_ignores_legacy_script(cx: &mut gpui::TestAppContext) {
    let tmp = fixture();
    let _guard = TestProfile;
    let legacy = tmp.path().join("Labs");
    fs::create_dir_all(legacy.join("plugins/star-rating")).unwrap();
    fs::write(
        legacy.join("plugins/star-rating/main.rhai"),
        "broken legacy script",
    )
    .unwrap();
    let path = tmp.path().join("local.jpg");
    let mut data = Data::default();
    data.enabled.insert(ID.into());
    data.values
        .insert(ID.into(), [(path.clone(), 4)].into_iter().collect());
    save(&legacy, &data).unwrap();
    drop(Runtime::initial(&legacy).unwrap());
    HOST.with_borrow_mut(|h| h.dir = tmp.path().join("Metadata"));
    cx.update(|cx| {
        let store = crate::settings::SettingsStore::global(cx);
        store.update(cx, |s, _| s.loaded = true);
        crate::plugins::ratings::follow(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(crate::plugins::ratings::preference(cx), Some(true)));
    assert_eq!(directory(), legacy);
    assert_eq!(menu(&[(path, false)])[0].4, Some(4));
    assert!(view(|r| r.errors.is_empty()));
}
