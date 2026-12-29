// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Seek cache scoped to a single archive read. Reuse the central directory when
//! validating records and resolving local headers. Never cached across opens.
use std::io::{self, Read, Seek, SeekFrom};
const PAGE: u64 = 64 * 1024;
const SLOTS: usize = 16;
/// Bounded page cache for one immutable archive stream.
pub struct DirectoryReader<R> {
    inner: R,
    pos: u64,
    physical: u64,
    len: u64,
    slots: Vec<(u64, Vec<u8>)>,
}
impl<R: Read + Seek> DirectoryReader<R> {
    /// Probe length and start at byte zero. Pages allocate lazily.
    pub fn new(mut inner: R) -> io::Result<Self> {
        let len = inner.seek(SeekFrom::End(0))?;
        Ok(Self {
            inner,
            pos: 0,
            physical: len,
            len,
            slots: Vec::new(),
        })
    }
}
impl<R: Read + Seek> Read for DirectoryReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || out.is_empty() {
            return Ok(0);
        }
        let page = self.pos / PAGE;
        let start = page * PAGE;
        let slot = (page % SLOTS as u64) as usize;
        if self.slots.len() <= slot {
            self.slots.resize_with(slot + 1, || (u64::MAX, vec![]));
        }
        let (id, bytes) = &mut self.slots[slot];
        if *id != page {
            *id = u64::MAX;
            if self.physical != start {
                self.inner.seek(SeekFrom::Start(start))?;
            }
            bytes.resize((self.len - start).min(PAGE) as usize, 0);
            self.physical = u64::MAX;
            self.inner.read_exact(bytes)?;
            self.physical = start + bytes.len() as u64;
            *id = page;
        }
        let n = (&bytes[(self.pos - start) as usize..]).read(out)?;
        self.pos += n as u64;
        Ok(n)
    }
}
impl<R: Read + Seek> Seek for DirectoryReader<R> {
    fn seek(&mut self, seek: SeekFrom) -> io::Result<u64> {
        self.pos = match seek {
            SeekFrom::Start(x) => Some(x),
            SeekFrom::Current(x) => self.pos.checked_add_signed(x),
            SeekFrom::End(x) => self.len.checked_add_signed(x),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn repeated_tail_and_cross_page() {
        let data = (0..(PAGE as usize * 19 + 123))
            .map(|n| n as u8)
            .collect::<Vec<_>>();
        let mut r = DirectoryReader::new(Cursor::new(&data)).unwrap();
        for offset in [PAGE - 7, PAGE * 17, PAGE - 7, 0, 19 * PAGE] {
            r.seek(SeekFrom::Start(offset)).unwrap();
            let mut b = [0; 112];
            r.read_exact(&mut b).unwrap();
            assert_eq!(b, data[offset as usize..offset as usize + 112]);
        }
        r.seek(SeekFrom::End(-5)).unwrap();
        let mut b = vec![];
        r.read_to_end(&mut b).unwrap();
        assert_eq!(b, data[data.len() - 5..]);
        assert!(r.seek(SeekFrom::End(i64::MIN)).is_err());
    }

    #[test]
    fn directory_scan_reuses_bytes() {
        use std::io::{BufReader, Write};
        struct Meter {
            src: Cursor<Vec<u8>>,
            bytes: usize,
            calls: usize,
        }
        impl Read for Meter {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                self.calls += 1;
                let n = self.src.read(out)?;
                self.bytes += n;
                Ok(n)
            }
        }
        impl Seek for Meter {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                self.src.seek(pos)
            }
        }
        fn scan(r: impl Read + Seek) {
            let z = zip::ZipArchive::new(r).unwrap();
            let pos = z.central_directory_start();
            assert_eq!(z.len(), 10000);
            super::super::records::Tail::read(&mut z.into_inner(), pos).unwrap();
        }
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..10000 {
            zip.start_file(
                format!("reports/doc{i}.txt"),
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            zip.write_all(b"example").unwrap();
        }
        let mut m = Meter {
            src: zip.finish().unwrap(),
            bytes: 0,
            calls: 0,
        };
        m.src.set_position(0);
        scan(BufReader::new(&mut m));
        let before = (m.bytes, m.calls);
        m.bytes = 0;
        m.calls = 0;
        scan(DirectoryReader::new(&mut m).unwrap());
        assert!(
            m.bytes < before.0 && m.calls < before.1,
            "archive reads (bytes, calls) {before:?} -> {:?}",
            (m.bytes, m.calls)
        );
    }
}
