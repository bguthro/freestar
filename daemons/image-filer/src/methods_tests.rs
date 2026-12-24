use super::*;
use crate::protocol::text;
use crate::testutil::{avi8, fits16, TempDir};

struct Fake;
impl Sources for Fake {
    fn kernel(&self) -> Option<Vec<u8>> {
        Some(b"kernel text".to_vec())
    }
    fn unit(&self, unit: &str) -> Option<Vec<u8>> {
        (unit == "dhcpcd.service").then(|| b"dhcp text".to_vec())
    }
    fn zwo_logs(&self) -> Vec<(String, Vec<u8>)> {
        vec![("log_imager.txt".into(), b"imager".to_vec())]
    }
}

fn env(d: &TempDir) -> Env {
    Env { store: Store::new(d.path().to_path_buf()), config_path: d.path().join("image-filer.json"), sources: Box::new(Fake) }
}

struct Reply {
    img: u8,
    data: u8,
    id: u8,
    plen: u32,
    b10: u8,
    b11: u8,
    h: [u8; 80],
    body: Vec<u8>,
}

impl Reply {
    fn text(&self) -> String {
        assert_eq!(self.img, 0, "not a text reply");
        String::from_utf8(self.body.clone()).unwrap()
    }
}

fn ask(e: &Env, line: &str) -> Reply {
    let parsed = protocol::parse(line.as_bytes()).expect("request parses");
    let r = handle(e, &parsed);
    let h = r.header;
    let body = r.body.read_all().unwrap();
    assert_eq!(u32::from_be_bytes([h[6], h[7], h[8], h[9]]) as usize, body.len(), "header length matches the body");
    Reply { img: h[13], data: h[14], id: h[15], plen: body.len() as u32, b10: h[10], b11: h[11], h, body }
}

fn store_with_media() -> TempDir {
    let d = TempDir::new();
    d.write("MyWorks/Lunar/2026-Lunar.mp4", b"video bytes");
    d.write("MyWorks/Lunar/2026-Lunar_thn.jpg", &[0xff, 0xd8, 1, 2, 3, 0xff, 0xd9]);
    d
}

#[test]
fn test_connection_text() {
    let d = TempDir::new();
    let r = ask(&env(&d), r#"{"id":1,"method":"test_connection"}"#);
    assert_eq!((r.img, r.data, r.id), (0, 0, 1));
    assert_eq!(r.text(), "server connected!");
    assert_eq!((r.b10, r.b11), (b's', b'!'));
}

#[test]
fn thumbnail_of_file_folder_missing_and_unnamed() {
    let d = store_with_media();
    let e = env(&d);
    for name in ["MyWorks/Lunar/2026-Lunar.mp4", "/MyWorks/Lunar/2026-Lunar.mp4", &format!("{}/MyWorks/Lunar/2026-Lunar.mp4", d.path().display()), "MyWorks/Lunar"] {
        let r = ask(&e, &format!(r#"{{"id":2,"method":"get_img_thumbnail","params":{{"name":"{name}"}}}}"#));
        assert_eq!((r.img, r.data), (4, 2), "{name}");
        assert_eq!(r.body, [0xff, 0xd8, 1, 2, 3, 0xff, 0xd9]);
        assert_eq!((r.b10, r.b11), (0xff, 0xd9));
    }
    let r = ask(&e, r#"{"id":3,"method":"get_img_thumbnail","params":{"name":"MyWorks/Lunar/nope.fit"}}"#);
    assert_eq!((r.data, r.text().as_str()), (1, text::FILE_NOT_EXIST));
    let r = ask(&e, r#"{"id":3,"method":"get_img_thumbnail","params":{"name":"2026-Lunar.mp4"}}"#);
    assert_eq!(r.text(), text::FILE_NOT_EXIST);
    let r = ask(&e, r#"{"id":4,"method":"get_img_thumbnail","params":{}}"#);
    assert_eq!(r.text(), text::EXPECTED_STRING);
    // a file with no stored thumbnail: there is nothing to send
    d.write("MyWorks/Lunar/other.fit", b"x");
    let r = ask(&e, r#"{"id":5,"method":"get_img_thumbnail","params":{"name":"MyWorks/Lunar/other.fit"}}"#);
    assert_eq!(r.text(), text::NO_IMAGE);
}

#[test]
fn thumbnail_that_is_a_symlink_out_is_refused() {
    let d = store_with_media();
    let outside = TempDir::new();
    let secret = outside.write("secret.jpg", b"top secret");
    d.write("MyWorks/Lunar/x.fit", b"x");
    std::os::unix::fs::symlink(&secret, d.path().join("MyWorks/Lunar/x_thn.jpg")).unwrap();
    let r = ask(&env(&d), r#"{"id":2,"method":"get_img_thumbnail","params":{"name":"MyWorks/Lunar/x.fit"}}"#);
    assert_eq!(r.data, 1);
    assert!(!String::from_utf8_lossy(&r.body).contains("secret"));
}

#[test]
fn get_img_file_offsets_and_types() {
    let d = store_with_media();
    let e = env(&d);
    let jpg = r#""name":"MyWorks/Lunar/2026-Lunar_thn.jpg""#;
    let r = ask(&e, &format!(r#"{{"id":11,"method":"get_img_file","params":{{{jpg},"offset":0}}}}"#));
    assert_eq!((r.img, r.data, r.plen), (4, 2, 7));
    let r = ask(&e, &format!(r#"{{"id":12,"method":"get_img_file","params":{{{jpg},"offset":3}}}}"#));
    assert_eq!((r.plen, r.body[0]), (4, 2));
    let r = ask(&e, &format!(r#"{{"id":13,"method":"get_img_file","params":{{{jpg},"offset":99}}}}"#));
    assert_eq!((r.img, r.data, r.plen, r.b10, r.b11), (4, 2, 0, 0, 0));
    let r = ask(&e, &format!(r#"{{"id":14,"method":"get_img_file","params":{{{jpg}}}}}"#));
    assert_eq!(r.plen, 7);
    let r = ask(&e, &format!(r#"{{"id":14,"method":"get_img_file","params":{{{jpg},"offset":-5}}}}"#));
    assert_eq!(r.plen, 7, "a negative offset is read as 0");
    let r = ask(&e, r#"{"id":15,"method":"get_img_file","params":{"name":"MyWorks/Lunar/2026-Lunar.mp4"}}"#);
    assert_eq!((r.img, r.data, r.body.as_slice()), (6, 2, b"video bytes".as_slice()));
    let r = ask(&e, r#"{"id":16,"method":"get_img_file","params":{"name":"MyWorks/Lunar/nope.jpg"}}"#);
    assert_eq!(r.text(), text::FILE_NOT_EXIST);
    let r = ask(&e, r#"{"id":17,"method":"get_img_file","params":{}}"#);
    assert_eq!(r.text(), text::EXPECTED_STRING);
    let r = ask(&e, r#"{"id":18,"method":"get_img_file","params":{"name":"MyWorks/Lunar"}}"#);
    assert_eq!(r.text(), text::FILE_NOT_EXIST, "a folder is not a file");
}

/// Entries of a one-or-more-entry ZIP, read without our own writer: (name, inflated bytes).
fn unzip(z: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut p = 0;
    while z[p..].starts_with(b"PK\x03\x04") {
        let method = u16::from_le_bytes([z[p + 8], z[p + 9]]);
        let csize = u32::from_le_bytes([z[p + 18], z[p + 19], z[p + 20], z[p + 21]]) as usize;
        let nlen = u16::from_le_bytes([z[p + 26], z[p + 27]]) as usize;
        let xlen = u16::from_le_bytes([z[p + 28], z[p + 29]]) as usize;
        let name = String::from_utf8(z[p + 30..p + 30 + nlen].to_vec()).unwrap();
        let data = &z[p + 30 + nlen + xlen..p + 30 + nlen + xlen + csize];
        let raw = if method == 8 { miniz_oxide::inflate::decompress_to_vec(data).unwrap() } else { data.to_vec() };
        out.push((name, raw));
        p += 30 + nlen + xlen + csize;
    }
    out
}

#[test]
fn get_fits_file_plain_and_compressed() {
    let d = store_with_media();
    let e = env(&d);
    let big: Vec<u8> = (0..30_000u32).map(|i| (i % 7) as u8).collect();
    d.write("MyWorks/Lunar/big.fit", &big);
    let r = ask(&e, r#"{"id":17,"method":"get_fits_file","params":{"name":"MyWorks/Lunar/big.fit","compress":false}}"#);
    assert_eq!((r.img, r.data, r.body.clone()), (6, 2, big.clone()));
    for params in [r#"{"name":"MyWorks/Lunar/big.fit","compress":true}"#, r#"{"name":"MyWorks/Lunar/big.fit"}"#, r#"["MyWorks/Lunar/big.fit"]"#] {
        let r = ask(&e, &format!(r#"{{"id":18,"method":"get_fits_file","params":{params}}}"#));
        assert_eq!((r.img, r.data), (6, 3), "{params}");
        assert_eq!(&r.body[..2], b"PK");
        assert!(r.plen < 30_000);
        assert_eq!(unzip(&r.body), vec![("big.fit".to_string(), big.clone())]);
    }
    let r = ask(&e, r#"{"id":19,"method":"get_fits_file","params":{"name":"MyWorks/Lunar/nope.fit","compress":false}}"#);
    assert_eq!(r.text(), text::OPEN_FILE_FAILED);
    let r = ask(&e, r#"{"id":20,"method":"get_fits_file","params":{}}"#);
    assert_eq!(r.text(), text::EXPECTED_STRING);
}

#[test]
fn get_img_file_of_fits_sends_the_pixels() {
    let d = TempDir::new();
    // fits16 stores f(x, y) with BZERO 32768, so pixel (x, y) reads x + 10*y
    let file = fits16(4, 2, |x, y| (x + 10 * y) as i16 + i16::MIN);
    for name in ["a.fit", "b.FITS", "c.fts"] {
        d.write(&format!("MyWorks/M31/{name}"), &file);
    }
    let e = env(&d);
    let get = |name: &str, offset: i64| ask(&e, &format!(r#"{{"id":5,"method":"get_img_file","params":{{"name":"MyWorks/M31/{name}","offset":{offset}}}}}"#));
    let want: Vec<u8> = [0u16, 1, 2, 3, 10, 11, 12, 13].iter().flat_map(|v| v.to_le_bytes()).collect();
    for name in ["a.fit", "b.FITS", "c.fts"] {
        let r = get(name, 0);
        assert_eq!((r.img, r.data, &r.body), (1, 2, &want), "{name}");
        // width, height, hfd, image id, no BAYERPAT
        assert_eq!((&r.h[16..20], &r.h[24..26], &r.h[28..30], r.h[27]), (&[0u8, 4, 0, 2][..], &[3u8, 232][..], &[0u8, 1][..], 0));
    }
    let r = get("a.fit", 13);
    assert_eq!((r.img, r.body.as_slice(), &r.h[16..20]), (1, &want[13..], &[0u8, 4, 0, 2][..]));
    let r = get("a.fit", 1000);
    assert_eq!((r.img, r.plen, r.b10, r.b11), (1, 0, 0, 0));
    assert!(!d.path().join("MyWorks/M31/a_thn.jpg").exists(), "stock writes no thumbnail here");
}

#[test]
fn get_img_file_of_a_broken_or_color_fits() {
    let d = TempDir::new();
    let good = fits16(4, 2, |_, _| 0);
    d.write("MyWorks/M31/text.fit", b"not a fits file");
    d.write("MyWorks/M31/cut.fit", &good[..2883]);
    let mut color = good.clone();
    let at = |c: &[u8], k: &str| c.windows(k.len()).position(|w| w == k.as_bytes()).unwrap();
    // NAXIS 2 -> 3 and NAXIS2 -> 1 plane of 4x1, three times
    let naxis = at(&color, "NAXIS   =");
    color[naxis + 29] = b'3';
    let h = at(&color, "NAXIS2  =");
    color[h + 29] = b'1';
    let end = at(&color, "END     ");
    color[end..end + 80].copy_from_slice(format!("{:<8}= {:>20}{:50}", "NAXIS3", "3", "").as_bytes());
    color[end + 80..end + 83].copy_from_slice(b"END");
    d.write("MyWorks/M31/color.fit", &color);
    let e = env(&d);
    let get = |name: &str| ask(&e, &format!(r#"{{"id":5,"method":"get_img_file","params":{{"name":"MyWorks/M31/{name}"}}}}"#));
    assert_eq!(get("text.fit").text(), text::OPEN_FILE_FAILED);
    assert_eq!(get("cut.fit").text(), text::FIT_FAILED);
    assert_eq!(get("nope.fit").text(), text::FILE_NOT_EXIST);
    let r = get("color.fit");
    assert_eq!((r.img, r.data, r.plen, &r.h[16..20]), (5, 2, 24, &[0u8, 4, 0, 1][..]));
}

#[test]
fn a_jpeg_of_a_bayer_fits_sets_byte_27() {
    let d = TempDir::new();
    let mut f = fits16(64, 48, |x, _| x as i16);
    d.write("MyWorks/M31/mono.fit", &f);
    let end = f.windows(8).position(|w| w == b"END     ").unwrap();
    f[end..end + 80].copy_from_slice(format!("{:<8}= {:<70}", "BAYERPAT", "'GRBG    '").as_bytes());
    f[end + 80..end + 83].copy_from_slice(b"END");
    d.write("MyWorks/M31/bayer.fit", &f);
    let e = env(&d);
    assert_eq!(ask(&e, &jpg_request("MyWorks/M31/mono.fit")).h[27], 0);
    assert_eq!(ask(&e, &jpg_request("MyWorks/M31/bayer.fit")).h[27], 1);
    let r = ask(&e, r#"{"id":5,"method":"get_img_file","params":{"name":"MyWorks/M31/bayer.fit"}}"#);
    assert_eq!((r.img, r.h[27], r.plen), (1, 1, 64 * 48 * 2));
}

fn jpg_request(name: &str) -> String {
    format!(r#"{{"id":22,"method":"get_img_file_in_jpg","params":{{"name":"{name}"}}}}"#)
}

#[test]
fn jpg_of_fits_writes_thumbnail_once() {
    let d = TempDir::new();
    d.write("MyWorks/M31/a.fit", &fits16(400, 300, |x, y| ((x * 7 + y * 3) % 4000) as i16 - 30000));
    let e = env(&d);
    let r = ask(&e, &jpg_request("MyWorks/M31/a.fit"));
    assert_eq!((r.img, r.data), (4, 2));
    assert_eq!(&r.body[..2], &[0xff, 0xd8]);
    let thn = d.path().join("MyWorks/M31/a_thn.jpg");
    let first = std::fs::read(&thn).expect("the thumbnail was written");
    assert_eq!(&first[..2], &[0xff, 0xd8]);
    assert!(first.len() < r.body.len(), "the thumbnail is the smaller picture");
    let t0 = std::fs::metadata(&thn).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    ask(&e, &jpg_request("MyWorks/M31/a.fit"));
    assert_eq!(std::fs::metadata(&thn).unwrap().modified().unwrap(), t0, "an existing thumbnail is not rewritten");
    assert_eq!(std::fs::read(&thn).unwrap(), first);
}

#[test]
fn jpg_of_fits_writes_nothing_when_never() {
    let d = TempDir::new();
    d.write("MyWorks/M31/a.fit", &fits16(64, 48, |x, _| x as i16));
    d.write("image-filer.json", br#"{"thumbnails":"never"}"#);
    let r = ask(&env(&d), &jpg_request("MyWorks/M31/a.fit"));
    assert_eq!((r.img, r.data), (4, 2), "the JPEG is still returned");
    assert!(!d.path().join("MyWorks/M31/a_thn.jpg").exists());
    let names: Vec<_> = std::fs::read_dir(d.path().join("MyWorks/M31")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 1, "{names:?}");
}

#[test]
fn jpg_of_avi_first_frame_writes_nothing() {
    let d = TempDir::new();
    d.write("MyWorks/V/v.avi", &avi8(8, 4, &(0..32).collect::<Vec<u8>>()));
    let r = ask(&env(&d), &jpg_request("MyWorks/V/v.avi"));
    assert_eq!((r.img, r.data), (4, 2));
    assert_eq!(std::fs::read_dir(d.path().join("MyWorks/V")).unwrap().count(), 1);
}

#[test]
fn jpg_of_other_types_missing_and_corrupt() {
    let d = store_with_media();
    d.write("MyWorks/Lunar/bad.fit", b"this is not a fits file");
    d.write("MyWorks/Lunar/bad.avi", b"this is not an avi file");
    let e = env(&d);
    assert_eq!(ask(&e, &jpg_request("MyWorks/Lunar/2026-Lunar.mp4")).text(), text::INVALID_PARAMS);
    assert_eq!(ask(&e, &jpg_request("MyWorks/Lunar/2026-Lunar_thn.jpg")).text(), text::INVALID_PARAMS);
    assert_eq!(ask(&e, &jpg_request("MyWorks/Lunar/nope.fit")).text(), text::FILE_NOT_EXIST);
    assert_eq!(ask(&e, &jpg_request("MyWorks/Lunar/bad.fit")).text(), text::FAIL_TO_OPERATE);
    assert_eq!(ask(&e, &jpg_request("MyWorks/Lunar/bad.avi")).text(), text::FAIL_TO_OPERATE);
    assert_eq!(ask(&e, r#"{"id":1,"method":"get_img_file_in_jpg","params":{}}"#).text(), text::EXPECTED_STRING);
}

#[test]
fn outside_root_is_file_not_exist_for_every_name_taking_method() {
    let d = store_with_media();
    let outside = TempDir::new();
    outside.write("secret.fit", b"secret");
    std::os::unix::fs::symlink(outside.path().join("secret.fit"), d.path().join("link.fit")).unwrap();
    let e = env(&d);
    for name in ["link.fit", "MyWorks/../../../../etc/hostname", "/etc/hostname", "../x"] {
        for m in ["get_img_thumbnail", "get_img_file", "get_img_file_in_jpg"] {
            let r = ask(&e, &format!(r#"{{"id":1,"method":"{m}","params":{{"name":"{name}"}}}}"#));
            assert_eq!(r.text(), text::FILE_NOT_EXIST, "{m} {name}");
        }
        let r = ask(&e, &format!(r#"{{"id":1,"method":"get_fits_file","params":{{"name":"{name}"}}}}"#));
        assert_eq!(r.text(), text::OPEN_FILE_FAILED, "get_fits_file {name}");
    }
}

#[test]
fn the_two_unresolved_methods_answer_as_stock_does() {
    let d = TempDir::new();
    let e = env(&d);
    for p in ["", r#","params":{"frame_type":"light"}"#, r#","params":{"frame_type":"dark"}"#, r#","params":{}"#, r#","params":"x""#, r#","params":{"frame_type":5}"#] {
        let r = ask(&e, &format!(r#"{{"id":25,"method":"get_batch_stack_thumbnail"{p}}}"#));
        assert_eq!(r.text(), text::NO_IMAGE, "{p}");
    }
    let r = ask(&e, r#"{"id":27,"method":"get_batch_stack_thumbnail","params":{"frame_type":"banana"}}"#);
    assert_eq!(r.text(), text::FAIL_TO_OPERATE);
    for page in [0, 1, 7] {
        let r = ask(&e, &format!(r#"{{"id":30,"method":"get_img_page_thumbnail","params":{{"page":{page}}}}}"#));
        assert_eq!(r.text(), text::OUT_OF_LIMIT);
    }
    let r = ask(&e, r#"{"id":32,"method":"get_img_page_thumbnail","params":{}}"#);
    assert_eq!(r.text(), text::EXPECTED_INT);
}

#[test]
fn server_log_zip_holds_the_collected_entries_only() {
    let d = TempDir::new();
    d.write("wpa_supplicant.log", b"SECRET");
    let r = ask(&env(&d), r#"{"id":4,"method":"get_server_log"}"#);
    assert_eq!((r.img, r.data), (6, 3));
    let names: Vec<_> = unzip(&r.body).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["tmp/zwo/log/dmesg.txt", "tmp/zwo/log/dhcpcd.txt", "tmp/zwo/log/log_imager.txt"]);
    assert!(!String::from_utf8_lossy(&r.body).contains("SECRET"));
}

#[test]
fn user_log_zip_with_and_without_the_log_folder() {
    let d = TempDir::new();
    let e = env(&d);
    assert_eq!(ask(&e, r#"{"id":38,"method":"get_user_log"}"#).text(), text::OPEN_FILE_FAILED);
    d.write("log/Autorun_Log_1.txt", b"one");
    d.write("log/other.txt", b"two");
    let r = ask(&e, r#"{"id":38,"method":"get_user_log"}"#);
    assert_eq!((r.img, r.data), (6, 3));
    assert_eq!(unzip(&r.body), vec![("Autorun_Log_1.txt".to_string(), b"one".to_vec())]);
}

#[test]
fn two_requests_for_one_missing_thumbnail_make_one_file() {
    let d = TempDir::new();
    d.write("MyWorks/M31/a.fit", &fits16(300, 200, |x, y| (((x ^ y) * 13) % 4000) as i16 - 30000));
    let e = std::sync::Arc::new(env(&d));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let e = e.clone();
            std::thread::spawn(move || ask(&e, &jpg_request("MyWorks/M31/a.fit")))
        })
        .collect();
    for h in handles {
        let r = h.join().unwrap();
        assert_eq!((r.img, r.data), (4, 2));
    }
    let mut names: Vec<String> = std::fs::read_dir(d.path().join("MyWorks/M31")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["a.fit", "a_thn.jpg"]);
}

#[test]
fn a_reply_is_capped_and_the_rest_is_read_with_an_offset() {
    let d = TempDir::new();
    let p = d.write("MyWorks/big.bin", b"");
    let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
    f.set_len(MAX_REPLY + 1000).unwrap(); // sparse
    let e = env(&d);
    let parsed = protocol::parse(br#"{"id":1,"method":"get_img_file","params":{"name":"MyWorks/big.bin"}}"#).unwrap();
    let r = handle(&e, &parsed);
    assert_eq!(u32::from_be_bytes([r.header[6], r.header[7], r.header[8], r.header[9]]) as u64, MAX_REPLY);
    let parsed = protocol::parse(format!(r#"{{"id":2,"method":"get_img_file","params":{{"name":"MyWorks/big.bin","offset":{MAX_REPLY}}}}}"#).as_bytes()).unwrap();
    let r = handle(&e, &parsed);
    assert_eq!(u32::from_be_bytes([r.header[6], r.header[7], r.header[8], r.header[9]]), 1000);
}

#[test]
fn conversions_run_one_at_a_time() {
    let d = TempDir::new();
    d.write("MyWorks/a.fit", &fits16(32, 32, |x, _| x as i16));
    let e = std::sync::Arc::new(env(&d));
    let held = imaging::convert_lock();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (e2, d2) = (e.clone(), done.clone());
    let t = std::thread::spawn(move || {
        let r = ask(&e2, &jpg_request("MyWorks/a.fit"));
        d2.store(true, std::sync::atomic::Ordering::SeqCst);
        r.img
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!done.load(std::sync::atomic::Ordering::SeqCst), "a conversion ran while another held the lock");
    drop(held);
    assert_eq!(t.join().unwrap(), 4);
}

#[test]
fn compressing_a_fits_file_waits_for_the_conversion_lock_too() {
    // Reading a whole file into memory to compress it is as heavy as a conversion: they share one lock,
    // or sixteen clients could hold 128 MiB each on a unit with 1750 MB.
    let d = TempDir::new();
    d.write("MyWorks/a.fit", &vec![1u8; 10_000]);
    let e = std::sync::Arc::new(env(&d));
    let held = imaging::convert_lock();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (e2, d2) = (e.clone(), done.clone());
    let t = std::thread::spawn(move || {
        let r = ask(&e2, r#"{"id":1,"method":"get_fits_file","params":{"name":"MyWorks/a.fit"}}"#);
        d2.store(true, std::sync::atomic::Ordering::SeqCst);
        (r.img, r.data)
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!done.load(std::sync::atomic::Ordering::SeqCst), "a compression ran while a conversion held the lock");
    drop(held);
    assert_eq!(t.join().unwrap(), (6, 3));
}

#[test]
fn log_bundles_wait_for_the_same_lock_as_conversions() {
    // A bundle is built in memory (journal output and every stock log): sixteen at once would be as heavy as sixteen
    // conversions, so they share the one lock.
    let d = TempDir::new();
    d.write("log/Autorun_Log_a.txt", b"x");
    let e = std::sync::Arc::new(env(&d));
    for method in ["get_server_log", "get_user_log"] {
        let held = imaging::convert_lock();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (e2, d2) = (e.clone(), done.clone());
        let line = format!(r#"{{"id":1,"method":"{method}"}}"#);
        let t = std::thread::spawn(move || {
            let r = ask(&e2, &line);
            d2.store(true, std::sync::atomic::Ordering::SeqCst);
            (r.img, r.data)
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!done.load(std::sync::atomic::Ordering::SeqCst), "{method} ran while a conversion held the lock");
        drop(held);
        assert_eq!(t.join().unwrap(), (6, 3), "{method}");
    }
}
