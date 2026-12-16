//! H.264 in RTP (RFC 6184), single NAL unit and FU-A packets.

use super::video::AccessUnit;

/// The largest packet, header included: below an Ethernet frame after IP and UDP.
pub const MTU: usize = 1400;
pub const PAYLOAD_TYPE: u8 = 96;

/// The NAL units of an Annex B stream, without their start codes.
pub fn nals(annex_b: &[u8]) -> Vec<&[u8]> {
    let mut starts = vec![];
    let mut i = 0;
    while i + 2 < annex_b.len() {
        if annex_b[i] == 0 && annex_b[i + 1] == 0 && annex_b[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts.iter().skip(1).map(|&(code, _)| if code > 0 && annex_b[code - 1] == 0 { code - 1 } else { code }).chain([annex_b.len()]);
    starts.iter().zip(ends).map(|(&(_, from), to)| &annex_b[from..to]).filter(|n| !n.is_empty()).collect()
}

/// The unit as RTP packets on the 90 kHz clock; the last has the marker bit.
pub fn packetize(unit: &AccessUnit, seq: &mut u16, ssrc: u32) -> Vec<Vec<u8>> {
    let stamp = (unit.pts_ms.wrapping_mul(90) as u32).to_be_bytes();
    let mut out: Vec<Vec<u8>> = vec![];
    let mut push = |payload: &[&[u8]]| {
        let mut p = vec![0x80, PAYLOAD_TYPE];
        p.extend(seq.to_be_bytes());
        p.extend(stamp);
        p.extend(ssrc.to_be_bytes());
        payload.iter().for_each(|part| p.extend_from_slice(part));
        *seq = seq.wrapping_add(1);
        out.push(p);
    };
    for nal in nals(&unit.data) {
        if nal.len() <= MTU - 12 {
            push(&[nal]);
            continue;
        }
        let chunks: Vec<&[u8]> = nal[1..].chunks(MTU - 14).collect();
        for (i, chunk) in chunks.iter().enumerate() {
            let ends = if i == 0 { 0x80 } else if i + 1 == chunks.len() { 0x40 } else { 0 };
            push(&[&[(nal[0] & 0xe0) | 28, ends | (nal[0] & 0x1f)], chunk]);
        }
    }
    if let Some(last) = out.last_mut() {
        last[1] |= 0x80;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(nal_len: usize) -> AccessUnit {
        let mut data = vec![0, 0, 0, 1, 0x65];
        data.extend((0..nal_len - 1).map(|i| (i % 250) as u8 + 2));
        AccessUnit { data, key: true, pts_ms: 1000 }
    }

    #[test]
    fn splits_annex_b_on_three_and_four_byte_start_codes() {
        assert_eq!(nals(&[0, 0, 0, 1, 7, 1, 0, 0, 1, 8, 2, 0, 0, 0, 1, 5]), vec![&[7, 1][..], &[8, 2], &[5]]);
        assert!(nals(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn a_small_nal_is_one_packet_with_marker() {
        let mut seq = 7;
        let p = packetize(&unit(100), &mut seq, 0x01020304);
        assert_eq!((p.len(), seq), (1, 8));
        assert_eq!((p[0][0], p[0][1]), (0x80, 0x80 | 96), "version 2, marker, payload type 96");
        assert_eq!(&p[0][2..4], &[0, 7]);
        assert_eq!(&p[0][4..8], &90_000u32.to_be_bytes(), "1000 ms on the 90 kHz clock");
        assert_eq!(&p[0][8..12], &[1, 2, 3, 4]);
        assert_eq!(p[0].len(), 12 + 100);
    }

    #[test]
    fn a_large_nal_is_fu_a_and_reassembles_to_the_same_bytes() {
        let u = unit(5000);
        let mut seq = 0;
        let p = packetize(&u, &mut seq, 1);
        assert!(p.len() > 3 && p.iter().all(|x| x.len() <= MTU));
        assert_eq!(p.iter().filter(|x| x[1] & 0x80 != 0).count(), 1);
        assert!(p.last().unwrap()[1] & 0x80 != 0);
        assert_eq!((p[0][13] & 0x80, p.last().unwrap()[13] & 0x40), (0x80, 0x40), "start and end bits");
        let mut nal = vec![(p[0][12] & 0xe0) | (p[0][13] & 0x1f)];
        for x in &p {
            assert_eq!(x[12] & 0x1f, 28);
            nal.extend(&x[14..]);
        }
        assert_eq!(nal, nals(&u.data)[0]);
    }

    #[test]
    fn sequence_numbers_run_on_across_units() {
        let mut seq = u16::MAX;
        packetize(&unit(10), &mut seq, 1);
        let p = packetize(&unit(10), &mut seq, 1);
        assert_eq!((seq, &p[0][2..4]), (1, &[0u8, 0][..]));
    }
}
