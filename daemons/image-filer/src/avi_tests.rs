use super::*;
use crate::testutil::avi8;

fn chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.extend((data.len() as u32).to_le_bytes());
    v.extend_from_slice(data);
    if data.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn list(kind: &[u8; 4], children: &[u8]) -> Vec<u8> {
    let mut body = kind.to_vec();
    body.extend_from_slice(children);
    chunk(b"LIST", &body)
}

fn avi(width: i32, height: i32, bits: u16, compression: &[u8; 4], frame: &[u8]) -> Vec<u8> {
    let mut strf = Vec::new();
    strf.extend(40u32.to_le_bytes());
    strf.extend(width.to_le_bytes());
    strf.extend(height.to_le_bytes());
    strf.extend(1u16.to_le_bytes());
    strf.extend(bits.to_le_bytes());
    strf.extend_from_slice(compression);
    strf.extend([0u8; 20]);
    let mut strh = b"vids".to_vec();
    strh.extend([0u8; 52]);
    let strl = list(b"strl", &[chunk(b"strh", &strh), chunk(b"strf", &strf)].concat());
    let hdrl = list(b"hdrl", &[chunk(b"avih", &[0u8; 56]), strl].concat());
    let movi = list(b"movi", &chunk(b"00db", frame));
    let mut body = b"AVI ".to_vec();
    body.extend(hdrl);
    body.extend(movi);
    let mut v = b"RIFF".to_vec();
    v.extend((body.len() as u32).to_le_bytes());
    v.extend(body);
    v
}

const RGB: [u8; 4] = [0, 0, 0, 0];

#[test]
fn avi_first_frame_gray_bottom_up() {
    let frame: Vec<u8> = (1..=12).collect(); // rows bottom to top: 1..4, 5..8, 9..12
    let img = first_frame(&avi(4, 3, 8, &RGB, &frame)).unwrap();
    assert_eq!((img.width, img.height, img.planes), (4, 3, 1));
    assert_eq!(img.data, [9., 10., 11., 12., 5., 6., 7., 8., 1., 2., 3., 4.]);
}

#[test]
fn avi_top_down_keeps_row_order() {
    let frame: Vec<u8> = (1..=8).collect();
    let img = first_frame(&avi(4, -2, 8, &RGB, &frame)).unwrap();
    assert_eq!((img.width, img.height), (4, 2));
    assert_eq!(img.data, [1., 2., 3., 4., 5., 6., 7., 8.]);
}

#[test]
fn avi_row_padding_is_dropped() {
    let frame = [1, 2, 3, 0xAA, 4, 5, 6, 0xAA];
    let img = first_frame(&avi(3, 2, 8, &RGB, &frame)).unwrap();
    assert_eq!(img.data, [4., 5., 6., 1., 2., 3.]);
}

#[test]
fn avi_rejects_compressed_and_other_depths() {
    assert_eq!(first_frame(&avi(4, 2, 8, b"MJPG", &[0; 8])), Err(ImageError::Unsupported));
    assert_eq!(first_frame(&avi(4, 2, 24, &RGB, &[0; 24])), Err(ImageError::Unsupported));
}

#[test]
fn avi_rejects_lying_sizes_and_junk() {
    // the frame is shorter than the header says
    assert_eq!(first_frame(&avi(4, 4, 8, &RGB, &[0; 5])), Err(ImageError::Malformed));
    // a chunk size that runs past the end of the file
    let mut a = avi(4, 2, 8, &RGB, &[0; 8]);
    let n = a.len();
    a[n - 12..n - 8].copy_from_slice(&0x7fff_ffffu32.to_le_bytes());
    assert!(first_frame(&a).is_err());
    assert_eq!(first_frame(b""), Err(ImageError::Malformed));
    assert_eq!(first_frame(b"RIFF\0\0\0\0AVI "), Err(ImageError::Malformed));
    assert_eq!(first_frame(b"not an avi file at all, just text"), Err(ImageError::Malformed));
}

#[test]
fn avi_rejects_huge_dimensions() {
    assert_eq!(first_frame(&avi(100_000, 100_000, 8, &RGB, &[0; 16])), Err(ImageError::TooLarge));
    assert!(first_frame(&avi(i32::MAX, i32::MIN, 8, &RGB, &[0; 16])).is_err());
}

#[test]
fn degenerate_avi_sizes_are_errors_and_never_panic() {
    // i32::MIN has no positive counterpart: `abs()` overflows (a panic in debug, a wrong size in release).
    for (w, h) in [(4, i32::MIN), (i32::MIN, 4), (0, 4), (4, 0), (-4, 4), (i32::MAX, i32::MAX), (i32::MAX, i32::MIN)] {
        let r = std::panic::catch_unwind(|| first_frame(&avi8(w, h, &[0u8; 16])));
        assert!(matches!(r, Ok(Err(_))), "{w}x{h} must be an error, got {r:?}");
    }
}
