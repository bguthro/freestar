// SPDX-License-Identifier: GPL-3.0-or-later
//! A minimal ZIP writer: deflate entries, CRC-32, no zip64, fixed timestamps (so output is deterministic).

const fn make_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static TABLE: [u32; 256] = make_table();

/// CRC-32 (IEEE) of `data`.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// 1980-01-01 00:00, so the archive does not depend on the clock.
const DOS_DATE: u16 = 0x0021;

struct Stored<'a> {
    name: &'a [u8],
    flags: u16,
    method: u16,
    crc: u32,
    payload: Vec<u8>,
    size: u32,
    offset: u32,
}

/// A ZIP archive holding `entries` in order. Every entry is deflated (or stored when that is smaller).
/// Entry names and sizes must fit the 16-bit and 32-bit ZIP fields; the caller caps them.
pub fn build(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut stored = Vec::with_capacity(entries.len());
    for (name, data) in entries {
        let deflated = miniz_oxide::deflate::compress_to_vec(data, 6);
        let (method, payload) = if !data.is_empty() && deflated.len() < data.len() { (8u16, deflated) } else { (0u16, data.to_vec()) };
        let st = Stored {
            name: name.as_bytes(),
            flags: if name.is_ascii() { 0 } else { 0x0800 },
            method,
            crc: crc32(data),
            payload,
            size: data.len() as u32,
            offset: out.len() as u32,
        };
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&st.flags.to_le_bytes());
        out.extend_from_slice(&st.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&st.crc.to_le_bytes());
        out.extend_from_slice(&(st.payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&st.size.to_le_bytes());
        out.extend_from_slice(&(st.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(st.name);
        out.extend_from_slice(&st.payload);
        stored.push(st);
    }
    let cd_start = out.len();
    for st in &stored {
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&0x0314u16.to_le_bytes()); // made by Unix, 2.0
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&st.flags.to_le_bytes());
        out.extend_from_slice(&st.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&st.crc.to_le_bytes());
        out.extend_from_slice(&(st.payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&st.size.to_le_bytes());
        out.extend_from_slice(&(st.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]); // extra, comment, disk, internal attributes
        out.extend_from_slice(&(0o100644u32 << 16).to_le_bytes());
        out.extend_from_slice(&st.offset.to_le_bytes());
        out.extend_from_slice(st.name);
    }
    let cd_size = (out.len() - cd_start) as u32;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(stored.len() as u16).to_le_bytes());
    out.extend_from_slice(&(stored.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&(cd_start as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
#[path = "zip_tests.rs"]
mod tests;
