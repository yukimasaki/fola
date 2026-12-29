// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! --bench ratings[-migrate] --bench-out FILE. Never opens a user's profile.
use super::*;
use std::{io::Write, process::ExitCode, time::Instant};

pub(crate) fn run(out: Option<&Path>, migrate: bool) -> ExitCode {
    let Some(path) = out else {
        return ExitCode::FAILURE;
    };
    let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) else {
        return ExitCode::FAILURE;
    };
    match measure(&mut file, migrate) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(file, "error: {e}");
            ExitCode::FAILURE
        }
    }
}
fn memory(file: &mut fs::File, key: &str) -> io::Result<()> {
    let (pw, w, pp, p) =
        crate::platform::sys::memory_use().ok_or_else(|| io::Error::other("Memory unavailable"))?;
    writeln!(
        file,
        "{key}_private: {p}\n{key}_working: {w}\n{key}_peak_private: {pp}\n{key}_peak_working: {pw}"
    )
}
fn measure(file: &mut fs::File, migrate: bool) -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let plugin = dir.join("plugins/star-rating");
    fs::create_dir_all(&plugin)?;
    fs::write(
        plugin.join("main.rhai"),
        include_str!("../../../../../labs/star-rating/main.rhai"),
    )?;
    let t = Instant::now();
    let mut data = Runtime::initial(dir)?.data;
    writeln!(file, "off_us: {}", t.elapsed().as_micros())?;
    if data.db.is_some() || dir.join("ratings.sqlite3").exists() {
        return Err(io::Error::other("Unexpected DB"));
    }
    memory(file, "off")?;
    let path = |i: usize| {
        dir.join(format!("folder{:04}", i / 1000))
            .join(format!("image{i:06}.jpg"))
    };
    let star = |i: usize| (i % 5 + 1) as u8;
    const SIZE: usize = 50000;
    if migrate {
        // Generate the fixture without materializing a legacy map in memory.
        let mut f = io::BufWriter::new(fs::File::create(dir.join("data.json"))?);
        f.write_all(br#"{"enabled":["star-rating"],"values":{"star-rating":{"#)?;
        for i in 0..SIZE {
            if i != 0 {
                f.write_all(b",")?
            }
            serde_json::to_writer(&mut f, &path(i))?;
            write!(f, ":{}", star(i))?;
        }
        f.write_all(b"}}}")?;
        f.flush()?;
        drop(f);
        let t = Instant::now();
        let rt = Runtime::initial(dir)?;
        writeln!(file, "migration_us: {}", t.elapsed().as_micros())?;
        memory(file, "migrated")?;
        if rt
            .data
            .db
            .as_ref()
            .is_none_or(|db| db.count.load(Ordering::Relaxed) != SIZE)
        {
            return Err(io::Error::other("Migration count"));
        }
        return Ok(());
    }
    Arc::make_mut(&mut data).enabled.insert(ID.into());
    let t = Instant::now();
    let rt = Runtime::load(dir, data)?;
    writeln!(file, "enable_us: {}", t.elapsed().as_micros())?;
    memory(file, "enabled")?;
    let db = rt.data.db.as_ref().unwrap();
    for first in (0..SIZE).step_by(500) {
        let batch: Vec<_> = (first..first + 500).map(|i| (path(i), star(i))).collect();
        db.write(&batch, false)?;
    }
    drop(rt);
    let t = Instant::now();
    let rt = Runtime::initial(dir)?;
    writeln!(file, "reopen_us: {}", t.elapsed().as_micros())?;
    memory(file, "reopened")?;
    let db = rt.data.db.as_ref().unwrap();
    let p = path(0);
    let t = Instant::now();
    db.fill(p.parent().unwrap())?;
    writeln!(file, "folder_1000_us: {}", t.elapsed().as_micros())?;
    let col = rt
        .columns
        .first()
        .ok_or_else(|| io::Error::other("Missing column"))?;
    let t = Instant::now();
    for _ in 0..10000 {
        if rt.value(col, std::hint::black_box(&p)) != 1 {
            return Err(io::Error::other("Cache miss"));
        }
    }
    writeln!(file, "cached_10000_us: {}", t.elapsed().as_micros())?;
    let mut samples = Vec::new();
    for i in 1..=100 {
        let item = [(p.clone(), star(i))];
        let t = Instant::now();
        db.write(&item, false)?;
        samples.push(t.elapsed().as_micros());
        if rt.value(col, &p) != star(i) {
            return Err(io::Error::other("Stale cache"));
        }
    }
    samples.sort_unstable();
    writeln!(
        file,
        "save_p50_us: {}\nsave_p95_us: {}",
        samples[49], samples[94]
    )?;
    let mut hits = 0;
    let t = Instant::now();
    db.scan(5, 5, |_, _| {
        hits += 1;
        true
    })?;
    writeln!(file, "stars5_us: {}\nhits: {hits}", t.elapsed().as_micros())?;
    memory(file, "active")?;
    let mut data = rt.data;
    Arc::make_mut(&mut data).enabled.remove(ID);
    let off = Runtime::load(dir, data)?;
    save(dir, &off.data)?;
    if off.data.db.is_some() || hits != 10000 {
        return Err(io::Error::other("Unexpected result"));
    }
    memory(file, "disabled")
}
