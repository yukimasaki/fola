// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Inclusive 32-bit arithmetic interval. Products and the range width need u64.
//! A missing suffix is zero. The encoder removes trailing zeroes at the end.

use super::{Error, Result};

const FULL: u64 = 1 << 32;
const HALF: u64 = FULL / 2;
const QUARTER: u64 = HALF / 2;

pub(super) struct Coder {
    lo: u64,
    hi: u64,
    code: u64,
    reading: bool,
    bits: Vec<bool>,
    cursor: usize,
    pending: usize,
}

impl Coder {
    pub(super) fn writer() -> Self {
        Self {
            lo: 0,
            hi: FULL - 1,
            code: 0,
            reading: false,
            bits: Vec::new(),
            cursor: 0,
            pending: 0,
        }
    }

    pub(super) fn reader(bits: Vec<bool>) -> Self {
        let mut a = Self {
            bits,
            reading: true,
            ..Self::writer()
        };
        for _ in 0..32 {
            a.feed();
        }
        a
    }

    pub(super) fn reading(&self) -> bool {
        self.reading
    }

    fn feed(&mut self) {
        let bit = self.bits.get(self.cursor).copied().unwrap_or(false);
        self.code = ((self.code << 1) & (FULL - 1)) | u64::from(bit);
        self.cursor += 1;
    }

    fn emit(&mut self, bit: bool) {
        self.bits.push(bit);
        self.bits.extend(std::iter::repeat_n(!bit, self.pending));
        self.pending = 0;
    }

    fn slot(&self, total: u64) -> u64 {
        ((self.code - self.lo + 1) * total - 1) / (self.hi - self.lo + 1)
    }

    fn step(&mut self, start: u64, freq: u64, total: u64) -> Result<()> {
        if freq == 0 || start + freq > total || total > (1 << 24) {
            return Err(Error);
        }
        let size = self.hi - self.lo + 1;
        self.hi = self.lo + size * (start + freq) / total - 1;
        self.lo += size * start / total;
        if self.reading && !(self.lo..=self.hi).contains(&self.code) {
            return Err(Error);
        }
        loop {
            let cut = if self.hi < HALF {
                0
            } else if self.lo >= HALF {
                HALF
            } else if self.lo >= QUARTER && self.hi < 3 * QUARTER {
                QUARTER
            } else {
                return Ok(());
            };
            if self.reading {
                self.code -= cut;
                self.feed();
            } else if cut == QUARTER {
                self.pending += 1;
            } else {
                self.emit(cut == HALF);
            }
            self.lo = 2 * (self.lo - cut);
            self.hi = 2 * (self.hi - cut) + 1;
        }
    }

    pub(super) fn number(&mut self, input: usize, total: usize) -> Result<usize> {
        if total == 0 || total > 1 << 24 {
            return Err(Error);
        }
        let n = if self.reading {
            self.slot(total as u64)
        } else {
            input as u64
        };
        if n >= total as u64 {
            return Err(Error);
        }
        self.step(n, 1, total as u64)?;
        Ok(n as usize)
    }

    pub(super) fn flag(&mut self, input: bool, yes: usize, total: usize) -> Result<bool> {
        if yes > total || total == 0 {
            return Err(Error);
        }
        let no = (total - yes) as u64;
        let bit = if self.reading {
            self.slot(total as u64) >= no
        } else {
            input
        };
        if bit {
            self.step(no, yes as u64, total as u64)?;
        } else {
            self.step(0, no, total as u64)?;
        }
        Ok(bit)
    }

    pub(super) fn finish(mut self) -> Vec<bool> {
        if self.lo != 0 || self.pending != 0 {
            self.emit(true);
        }
        while self.bits.last() == Some(&false) {
            self.bits.pop();
        }
        self.bits
    }
}
