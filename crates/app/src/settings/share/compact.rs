// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Case-sensitive base 62. Never parse these codes as commands, URLs or file paths.

use super::{Error, Result};

const ALPHABET: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const LIMIT: usize = 256;

// The nibble identifies the codec, not the number of settings or releases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Version {
    Base = 5,
    Extended = 6,
}

fn crc(bytes: &[u8]) -> u16 {
    let mut c = 0xffffu16;
    for &b in b"Isark-share/alnum62/".iter().chain(bytes) {
        c ^= u16::from(b) << 8;
        for _ in 0..8 {
            c = (c << 1) ^ if c & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    c
}

// Short, bounded integers. Accumulate in little-endian digits, then return big-endian.
fn radix(input: impl Iterator<Item = u8>, from: u16, to: u16) -> Vec<u8> {
    let mut out = Vec::new();
    for x in input {
        let mut carry = u16::from(x);
        for digit in &mut out {
            carry += u16::from(*digit) * from;
            *digit = (carry % to) as u8;
            carry /= to;
        }
        while carry > 0 {
            out.push((carry % to) as u8);
            carry /= to;
        }
    }
    out.reverse();
    out
}

pub(super) fn encode(version: Version, mut bits: Vec<bool>) -> Result<String> {
    // Rank a finite binary fraction without storing its length. Its last bit is
    // always one, so replace that bit by a leading one to preserve leading zeroes.
    match bits.pop() {
        Some(true) => bits.insert(0, true),
        Some(false) => return Err(Error),
        None => {}
    }
    bits.extend((0..4).rev().map(|i| version as u8 & (1 << i) != 0));
    let mut bytes = radix(bits.into_iter().map(u8::from), 2, 256);
    bytes.extend(crc(&bytes).to_be_bytes());
    let digits = radix(bytes.into_iter(), 256, 62);
    if digits.len() > LIMIT {
        return Err(Error);
    }
    Ok(digits
        .into_iter()
        .map(|i| char::from(ALPHABET[i as usize]))
        .collect())
}

pub(super) fn decode(text: &str) -> Result<(Version, Vec<bool>)> {
    if text.is_empty() || text.len() > LIMIT || text.starts_with(char::from(ALPHABET[0])) {
        return Err(Error);
    }
    let digits = text
        .bytes()
        .map(|b| {
            ALPHABET
                .iter()
                .position(|x| *x == b)
                .map(|i| i as u8)
                .ok_or(Error)
        })
        .collect::<Result<Vec<_>>>()?;
    let bytes = radix(digits.into_iter(), 62, 256);
    if bytes.len() < 3 {
        return Err(Error);
    }
    let (record, check) = bytes.split_at(bytes.len() - 2);
    if check != crc(record).to_be_bytes() {
        return Err(Error);
    }
    let version = match record[record.len() - 1] & 15 {
        5 => Version::Base,
        6 => Version::Extended,
        _ => return Err(Error),
    };
    let mut bits = radix(record.iter().copied(), 256, 2);
    // Rank zero is valid (all defaults). The leading zero of version 0101
    // disappears during base conversion, leaving only three bits in that case.
    bits.truncate(bits.len().saturating_sub(4));
    if !bits.is_empty() {
        bits.remove(0);
        bits.push(1);
    }
    Ok((version, bits.into_iter().map(|d| d != 0).collect()))
}
