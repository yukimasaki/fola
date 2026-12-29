// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Single-writer fixture. One length-delimited CRC frame per transaction.
//! Text payload: rows of rating, directory and name. Binary: reuse the
//! previous directory within a frame. Both indexes hold identical values.
use super::*;
use std::io::{BufRead, BufReader, BufWriter, Read};
type Row = (String, String, u8);
type Index = BTreeMap<String, BTreeMap<String, u8>>;
pub(super) struct Log {
    file: fs::File,
    binary: bool,
    index: Index,
}
pub(super) fn path(binary: bool) -> &'static str {
    if binary { "ratings.bin" } else { "ratings.txt" }
}
fn frame(rows: &[Row], binary: bool) -> Vec<u8> {
    let mut b = vec![];
    let mut prev = "";
    for (d, k, v) in rows {
        if binary {
            let dir = if d == prev { "" } else { d.as_str() };
            b.extend(u16::try_from(dir.len()).unwrap().to_le_bytes());
            b.extend(u16::try_from(k.len()).unwrap().to_le_bytes());
            b.push(*v);
            b.extend_from_slice(dir.as_bytes());
            b.extend_from_slice(k.as_bytes());
            prev = d;
        } else {
            writeln!(b, "{v}\t{d}\t{k}").unwrap();
        }
    }
    let crc = crc32fast::hash(&b);
    let mut result = vec![];
    if binary {
        result.extend(u32::try_from(b.len()).unwrap().to_le_bytes());
        result.extend(crc.to_le_bytes());
    } else {
        writeln!(result, "{:08x} {crc:08x}", b.len()).unwrap();
    }
    result.extend(b);
    result
}
fn apply(map: &mut Index, d: &str, k: &str, v: u8) {
    assert!(!d.is_empty() && !k.is_empty() && v <= 5);
    if v == 0 {
        if let Some(m) = map.get_mut(d) {
            m.remove(k);
            if m.is_empty() {
                map.remove(d);
            }
        }
    } else if let Some(m) = map.get_mut(d) {
        m.insert(k.to_owned(), v);
    } else {
        map.insert(d.to_owned(), BTreeMap::from([(k.to_owned(), v)]));
    }
}
fn decode(mut b: &[u8], binary: bool, index: &mut Index) {
    if binary {
        let mut last = "";
        while !b.is_empty() {
            let a = u16::from_le_bytes(b[..2].try_into().unwrap()) as usize;
            let c = u16::from_le_bytes(b[2..4].try_into().unwrap()) as usize;
            let v = b[4];
            b = &b[5..];
            if a != 0 {
                last = str::from_utf8(&b[..a]).unwrap();
            }
            let k = str::from_utf8(&b[a..a + c]).unwrap();
            apply(index, last, k, v);
            b = &b[a + c..];
        }
    } else {
        for line in str::from_utf8(b).unwrap().lines() {
            let mut parts = line.splitn(3, '\t');
            let v = parts.next().unwrap().parse().unwrap();
            apply(index, parts.next().unwrap(), parts.next().unwrap(), v);
        }
    }
}
impl Log {
    pub(super) fn open(binary: bool) -> Self {
        let file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .open(path(binary))
            .unwrap();
        let mut r = BufReader::with_capacity(65536, file);
        let mut index = Index::new();
        let mut end = 0;
        let mut body = Vec::new();
        while !r.fill_buf().unwrap().is_empty() {
            let mut h = [0; 18];
            let header = if binary { 8 } else { 18 };
            if let Err(e) = r.read_exact(&mut h[..header]) {
                assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof);
                break;
            }
            let (n, crc) = if binary {
                (
                    u32::from_le_bytes(h[..4].try_into().unwrap()),
                    u32::from_le_bytes(h[4..8].try_into().unwrap()),
                )
            } else {
                let hex = |a: &[u8]| u32::from_str_radix(str::from_utf8(a).unwrap(), 16).unwrap();
                (hex(&h[..8]), hex(&h[9..17]))
            };
            assert!(n > 0 && n <= 1024 * 1024);
            body.resize(n as usize, 0);
            if let Err(e) = r.read_exact(&mut body) {
                assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof);
                break;
            }
            assert_eq!(crc32fast::hash(&body), crc, "bad frame CRC");
            decode(&body, binary, &mut index);
            end += header as u64 + n as u64;
        }
        let file = r.into_inner();
        // Only an incomplete suffix is discarded. A complete corrupt frame fails closed.
        if file.metadata().unwrap().len() != end {
            let repair = fs::OpenOptions::new()
                .write(true)
                .open(path(binary))
                .unwrap();
            repair.set_len(end).unwrap();
            repair.sync_all().unwrap();
        }
        Self {
            file,
            binary,
            index,
        }
    }
    pub(super) fn folder(&self, d: &str) -> HashMap<String, u8> {
        self.index
            .get(d)
            .into_iter()
            .flatten()
            .map(|(k, &v)| (k.clone(), v))
            .collect()
    }
    pub(super) fn find(&self, limit: usize) -> Vec<PathBuf> {
        self.index
            .iter()
            .flat_map(|(d, m)| {
                m.iter()
                    .filter(|(_, v)| **v >= 4)
                    .map(move |(k, _)| Path::new(d).join(k))
            })
            .take(limit)
            .collect()
    }
    pub(super) fn append(&mut self, rows: &[Row], partial: bool) {
        let b = frame(rows, self.binary);
        if partial {
            self.file.write_all(&b[..b.len() / 2]).unwrap();
            self.file.sync_all().unwrap();
            stop_here();
        }
        self.file.write_all(&b).unwrap();
        self.file.sync_all().unwrap();
        for (d, k, v) in rows {
            apply(&mut self.index, d, k, *v);
        }
    }
    pub(super) fn compact(self, interrupt: bool) {
        let bin = self.binary;
        drop(self.file);
        let rows = self
            .index
            .into_iter()
            .flat_map(|(d, m)| m.into_iter().map(move |(k, v)| (d.clone(), k, v)));
        write_snapshot(rows, bin, interrupt);
    }
}
pub(super) fn write_snapshot(mut rows: impl Iterator<Item = Row>, bin: bool, interrupt: bool) {
    let mut f = BufWriter::new(fs::File::create("snapshot.tmp").unwrap());
    loop {
        let batch: Vec<_> = rows.by_ref().take(128).collect();
        if batch.is_empty() {
            break;
        }
        f.write_all(&frame(&batch, bin)).unwrap();
        if interrupt {
            f.flush().unwrap();
            stop_here();
        }
    }
    f.flush().unwrap();
    f.get_ref().sync_all().unwrap();
    drop(f);
    fs::rename("snapshot.tmp", path(bin)).unwrap();
}
