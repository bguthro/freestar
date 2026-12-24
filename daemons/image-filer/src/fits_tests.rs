use super::*;
use crate::imaging::MAX_INPUT;

fn card(k: &str, v: &str) -> Vec<u8> {
    format!("{k:<8}= {v:>20}").into_bytes().into_iter().chain(std::iter::repeat(b' ')).take(80).collect()
}

fn fits(extra: &[(&str, &str)], data: &[u8]) -> Vec<u8> {
    let mut h: Vec<u8> = card("SIMPLE", "T");
    for (k, v) in extra {
        h.extend(card(k, v));
    }
    h.extend(format!("{:<80}", "END").bytes());
    while !h.len().is_multiple_of(2880) {
        h.push(b' ');
    }
    h.extend_from_slice(data);
    while !h.len().is_multiple_of(2880) {
        h.push(0);
    }
    h
}

fn be16(v: &[i16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

#[test]
fn fits_reads_16bit_with_bzero_keeping_file_row_order() {
    // physical values 1..4 / 11..14 / 21..24, stored as value - 32768; the Seestar writes the top row first
    let phys: Vec<i16> = [1, 2, 3, 4, 11, 12, 13, 14, 21, 22, 23, 24].iter().map(|v: &i32| (*v - 32768) as i16).collect();
    let f = fits(&[("BITPIX", "16"), ("NAXIS", "2"), ("NAXIS1", "4"), ("NAXIS2", "3"), ("BZERO", "32768"), ("BSCALE", "1")], &be16(&phys));
    let img = read(&f).unwrap();
    assert_eq!((img.width, img.height, img.planes), (4, 3, 1));
    assert_eq!(img.data, [1., 2., 3., 4., 11., 12., 13., 14., 21., 22., 23., 24.]);
}

#[test]
fn fits_reads_8_and_32_and_float() {
    let f8 = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "2"), ("NAXIS2", "2")], &[1, 2, 3, 4]);
    assert_eq!(read(&f8).unwrap().data, [1., 2., 3., 4.]);
    let d32: Vec<u8> = [-5i32, 70000].iter().flat_map(|x| x.to_be_bytes()).collect();
    let f32_ = fits(&[("BITPIX", "32"), ("NAXIS", "2"), ("NAXIS1", "2"), ("NAXIS2", "1")], &d32);
    assert_eq!(read(&f32_).unwrap().data, [-5., 70000.]);
    let dfl: Vec<u8> = [0.5f32, 1.5].iter().flat_map(|x| x.to_be_bytes()).collect();
    let ff = fits(&[("BITPIX", "-32"), ("NAXIS", "2"), ("NAXIS1", "2"), ("NAXIS2", "1")], &dfl);
    assert_eq!(read(&ff).unwrap().data, [0.5, 1.5]);
}

#[test]
fn fits_applies_bscale() {
    let f = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "2"), ("NAXIS2", "1"), ("BSCALE", "2.0"), ("BZERO", "10")], &[1, 2]);
    assert_eq!(read(&f).unwrap().data, [12., 14.]);
}

#[test]
fn fits_three_planes_are_plane_major() {
    let f = fits(&[("BITPIX", "8"), ("NAXIS", "3"), ("NAXIS1", "2"), ("NAXIS2", "1"), ("NAXIS3", "3")], &[1, 2, 3, 4, 5, 6]);
    let img = read(&f).unwrap();
    assert_eq!((img.planes, img.data.clone()), (3, vec![1., 2., 3., 4., 5., 6.]));
}

#[test]
fn fits_ignores_comments_and_other_cards() {
    let mut f = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "1"), ("NAXIS2", "1")], &[9]);
    // overwrite the NAXIS2 card with one that has a comment
    let c = format!("{:<80}", "NAXIS2  =                    1 / the height");
    let at = 80 * 4;
    f[at..at + 80].copy_from_slice(c.as_bytes());
    assert_eq!(read(&f).unwrap().data, [9.]);
}

#[test]
fn fits_rejects_no_end() {
    let mut f = card("SIMPLE", "T");
    while f.len() < 2880 {
        f.extend(std::iter::repeat_n(b' ', 80));
    }
    f.truncate(2880);
    assert_eq!(read(&f), Err(ImageError::Malformed));
    assert_eq!(read(b""), Err(ImageError::Malformed));
    assert_eq!(read(b"not a fits file at all"), Err(ImageError::Malformed));
}

#[test]
fn fits_rejects_huge_dimensions_without_allocating() {
    let f = fits(&[("BITPIX", "16"), ("NAXIS", "2"), ("NAXIS1", "4000000000"), ("NAXIS2", "4000000000")], &[]);
    assert_eq!(read(&f), Err(ImageError::TooLarge));
    let g = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "18446744073709551615"), ("NAXIS2", "18446744073709551615")], &[]);
    assert!(matches!(read(&g), Err(ImageError::TooLarge) | Err(ImageError::Malformed)));
}

#[test]
fn fits_rejects_short_data_and_zero_dimensions() {
    let f = fits(&[("BITPIX", "16"), ("NAXIS", "2"), ("NAXIS1", "100"), ("NAXIS2", "100")], &[0; 100]);
    assert_eq!(read(&f), Err(ImageError::Malformed));
    let z = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "0"), ("NAXIS2", "4")], &[]);
    assert_eq!(read(&z), Err(ImageError::Malformed));
}

#[test]
fn fits_rejects_bscale_zero_and_bad_bitpix_and_axes() {
    let base = |bp: &str, naxis: &str| fits(&[("BITPIX", bp), ("NAXIS", naxis), ("NAXIS1", "1"), ("NAXIS2", "1")], &[0; 8]);
    assert_eq!(read(&base("64", "2")), Err(ImageError::Unsupported));
    assert_eq!(read(&base("0", "2")), Err(ImageError::Unsupported));
    assert_eq!(read(&base("8", "1")), Err(ImageError::Unsupported));
    let b0 = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "1"), ("NAXIS2", "1"), ("BSCALE", "0")], &[1]);
    assert_eq!(read(&b0), Err(ImageError::Malformed));
    let four = fits(&[("BITPIX", "8"), ("NAXIS", "3"), ("NAXIS1", "1"), ("NAXIS2", "1"), ("NAXIS3", "4")], &[0; 8]);
    assert_eq!(read(&four), Err(ImageError::Unsupported));
}

#[test]
fn fits_rejects_oversized_input() {
    let big = vec![0u8; MAX_INPUT + 1];
    assert_eq!(read(&big), Err(ImageError::TooLarge));
}

/// A w x h frame whose sites hold `r`, `g`, `b` according to `pattern` (top-left, top-right, bottom-left, bottom-right).
fn mosaic(pattern: &str, w: usize, h: usize, (r, g, b): (u8, u8, u8)) -> Vec<u8> {
    let p: Vec<char> = pattern.chars().collect();
    let data: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (y, x))).map(|(y, x)| match p[(y % 2) * 2 + x % 2] {
        'R' => r,
        'G' => g,
        _ => b,
    }).collect();
    fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", &w.to_string()), ("NAXIS2", &h.to_string()), ("BAYERPAT", &format!("'{pattern}'"))], &data)
}

#[test]
fn bayer_frame_becomes_three_planes_with_the_right_color_in_every_pattern() {
    for pattern in ["RGGB", "BGGR", "GRBG", "GBRG"] {
        let img = read(&mosaic(pattern, 6, 5, (200, 100, 20))).unwrap();
        assert_eq!((img.width, img.height, img.planes), (6, 5, 3), "{pattern}");
        let n = 6 * 5;
        for i in 0..n {
            assert_eq!((img.data[i], img.data[n + i], img.data[2 * n + i]), (200., 100., 20.), "{pattern} pixel {i}");
        }
    }
}

#[test]
fn bayer_interpolates_between_neighbors() {
    // GRBG, one row of reds 0 and 100 at x=1 and x=3 on row 0: the green site at x=2 sees red 0 and 100 beside it.
    let data = [50, 0, 50, 100, 50, 50, 50, 50, 50, 0, 50, 100, 50, 50, 50, 50];
    let f = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "4"), ("NAXIS2", "4"), ("BAYERPAT", "'GRBG'")], &data);
    let img = read(&f).unwrap();
    assert_eq!(img.data[2], 50.); // red plane, row 0, x=2: mean of the reds at x=1 and x=3
    assert_eq!(img.data[1], 0.); // a red site keeps its own value
}

#[test]
fn stacks_that_carry_bayerpat_are_left_alone() {
    let f = fits(&[("BITPIX", "8"), ("NAXIS", "3"), ("NAXIS1", "2"), ("NAXIS2", "2"), ("NAXIS3", "3"), ("BAYERPAT", "'GRBG'")], &[1; 12]);
    let img = read(&f).unwrap();
    assert_eq!((img.planes, img.data.len()), (3, 12));
}

#[test]
fn unknown_or_absent_bayer_pattern_stays_gray() {
    let f = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "2"), ("NAXIS2", "2"), ("BAYERPAT", "'XXXX'")], &[1, 2, 3, 4]);
    assert_eq!(read(&f).unwrap().planes, 1);
}

#[test]
fn bayer_handles_one_pixel_wide_frames_without_panicking() {
    let f = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "1"), ("NAXIS2", "3"), ("BAYERPAT", "'RGGB'")], &[1, 2, 3]);
    assert_eq!(read(&f).unwrap().planes, 3);
}

#[test]
fn bayer_pattern_card_with_a_trailing_comment_is_understood() {
    // Exactly as the Seestar writes it: BAYERPAT= 'GRBG    '           / Bayer pattern
    let mut f = fits(&[("BITPIX", "8"), ("NAXIS", "2"), ("NAXIS1", "2"), ("NAXIS2", "2"), ("BAYERPAT", "'GRBG'")], &[1, 2, 3, 4]);
    let c = format!("{:<80}", "BAYERPAT= 'GRBG    '           / Bayer pattern");
    let at = 80 * 5;
    f[at..at + 80].copy_from_slice(c.as_bytes());
    assert_eq!(read(&f).unwrap().planes, 3);
}

/// Hands out one byte per `read` call and counts what it was asked for.
struct Trickle<'a> {
    data: &'a [u8],
    pos: usize,
    served: std::rc::Rc<std::cell::Cell<usize>>,
}
impl std::io::Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.data.len() || buf.is_empty() {
            return Ok(0);
        }
        buf[0] = self.data[self.pos];
        self.pos += 1;
        self.served.set(self.pos);
        Ok(1)
    }
}

#[test]
fn a_streamed_read_gives_the_same_image_and_stops_at_the_end_of_the_data() {
    let phys: Vec<i16> = (0..4 * 3 * 3).map(|v: i32| (v * 100 - 32768) as i16).collect();
    let mut file = fits(&[("BITPIX", "16"), ("NAXIS", "3"), ("NAXIS1", "4"), ("NAXIS2", "3"), ("NAXIS3", "3"), ("BZERO", "32768")], &be16(&phys));
    let whole = read(&file).unwrap();
    let data_end = file.len(); // header + padded data
    file.extend(std::iter::repeat_n(0xAA, 100_000)); // trailing bytes a streamed read must not touch
    let served = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut r = Trickle { data: &file, pos: 0, served: served.clone() };
    let streamed = read_from(&mut r, file.len() as u64).unwrap();
    assert_eq!(streamed, whole);
    assert!(served.get() <= data_end, "read {} bytes, the file's header and data end at {data_end}", served.get());
}

#[test]
fn a_streamed_read_of_a_truncated_file_is_malformed_and_a_huge_length_is_refused_before_reading() {
    let f = fits(&[("BITPIX", "16"), ("NAXIS", "2"), ("NAXIS1", "100"), ("NAXIS2", "100")], &[0; 100]);
    assert_eq!(read_from(&mut &f[..], f.len() as u64), Err(ImageError::Malformed));
    let mut never = std::io::empty();
    assert_eq!(read_from(&mut never, (MAX_INPUT as u64) + 1), Err(ImageError::TooLarge));
}

// The raw pixels stock sends for `get_img_file` of a FITS file (probed against the stock imager 3.5.0).
fn px(f: &[u8]) -> Result<Pixels, PixelError> {
    pixels(&mut &f[..], f.len() as u64)
}

fn u16s(p: &Pixels) -> Vec<u16> {
    p.data.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

fn small(bitpix: &str, extra: &[(&str, &str)], data: &[u8]) -> Vec<u8> {
    let mut cards = vec![("BITPIX", bitpix), ("NAXIS", "2"), ("NAXIS1", "4"), ("NAXIS2", "1")];
    cards.extend_from_slice(extra);
    fits(&cards, data)
}

#[test]
fn pixels_are_little_endian_u16_and_a_bayer_frame_is_not_demosaiced() {
    let stored = be16(&[-32768, -32767, 0, 32767]);
    let p = px(&small("16", &[("BZERO", "32768"), ("BAYERPAT", "'XXXX'")], &stored)).unwrap();
    assert_eq!((p.width, p.height, p.color, p.bayer), (4, 1, false, true), "any BAYERPAT card counts");
    assert_eq!(u16s(&p), [0, 1, 32768, 65535]);
    let p = px(&small("8", &[], &[0, 1, 254, 255])).unwrap();
    assert_eq!((p.bayer, u16s(&p)), (false, vec![0, 1, 254, 255]));
}

#[test]
fn pixels_of_three_planes_are_interleaved_and_other_counts_give_the_first() {
    let cube = |n: &str| fits(&[("BITPIX", "8"), ("NAXIS", "3"), ("NAXIS1", "2"), ("NAXIS2", "1"), ("NAXIS3", n)], &[1, 2, 11, 12, 21, 22]);
    let p = px(&cube("3")).unwrap();
    assert_eq!((p.color, u16s(&p)), (true, vec![1, 11, 21, 2, 12, 22]));
    let p = px(&cube("2")).unwrap();
    assert_eq!((p.color, u16s(&p)), (false, vec![1, 2]));
}

#[test]
fn pixel_values_truncate_and_must_fit_u16() {
    let float = |v: [f32; 4]| px(&small("-32", &[], &v.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<_>>()));
    assert_eq!(u16s(&float([0.6, 2.5, 65535.4, -0.4]).unwrap()), [0, 2, 65535, 0]);
    for bad in [65536.0, -1.0, f32::NAN] {
        assert_eq!(float([bad, 0.0, 0.0, 0.0]).unwrap_err(), PixelError::Read, "{bad}");
    }
}

#[test]
fn pixel_errors_tell_a_bad_header_from_bad_data() {
    let good = small("16", &[("BZERO", "32768")], &be16(&[0; 4]));
    for f in [&b""[..], b"not a fits file", &good[..1000]] {
        assert_eq!(px(f).unwrap_err(), PixelError::Open);
    }
    assert_eq!(px(&good[..2880]).unwrap_err(), PixelError::Read, "header without data");
    assert_eq!(px(&good[..2883]).unwrap_err(), PixelError::Read, "data cut short");
    assert_eq!(px(&fits(&[("BITPIX", "8"), ("NAXIS", "1"), ("NAXIS1", "4")], &[0; 4])).unwrap_err(), PixelError::Read);
}
