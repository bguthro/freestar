mod common;
use common::*;
use freestar_image_filer::server::Options;
use std::io::{Read, Write};
use std::time::Duration;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn structured(rng: &mut Rng) -> Vec<u8> {
    let methods = ["test_connection", "get_img_thumbnail", "get_img_file", "get_img_file_in_jpg", "get_fits_file", "get_server_log", "get_user_log", "get_batch_stack_thumbnail", "get_img_page_thumbnail", "bogus"];
    let names = ["MyWorks/a.fit", "../../etc/passwd", "/etc/hostname", "", "MyWorks", "a\\u0000b", "MyWorks/../../x", "\u{1F4A5}", "/boot/Image/MyWorks/a.fit"];
    let m = methods[rng.below(methods.len() as u64) as usize];
    let n = names[rng.below(names.len() as u64) as usize];
    let params = match rng.below(6) {
        0 => format!(r#"{{"name":"{n}"}}"#),
        1 => format!(r#"{{"name":"{n}","offset":{},"compress":{}}}"#, rng.next() as i64 - (1 << 30), rng.below(2) == 1),
        2 => format!(r#"["{n}"]"#),
        3 => format!(r#"{{"page":{},"frame_type":{}}}"#, rng.next(), if rng.below(2) == 0 { "\"light\"".into() } else { rng.next().to_string() }),
        4 => "null".to_string(),
        _ => "[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[".to_string(),
    };
    let id = match rng.below(4) {
        0 => "1".to_string(),
        1 => "\"x\"".to_string(),
        2 => format!("{}", rng.next() as i64 - (1 << 40)),
        _ => "1.5e300".to_string(),
    };
    format!("{{\"id\":{id},\"method\":\"{m}\",\"params\":{params}}}\r\n").into_bytes()
}

#[test]
fn fuzz_never_panics_and_server_survives() {
    watch_panics();
    let d = Dir::new();
    d.write("MyWorks/a.fit", b"SIMPLE  =                    T");
    d.write("MyWorks/a_thn.jpg", &[0xff, 0xd8, 0xff, 0xd9]);
    let r = start(&d.0, Options::default());
    let mut rng = Rng(42);
    for i in 0..1500 {
        let mut s = connect(&r);
        s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        let data: Vec<u8> = match i % 6 {
            0 => (0..rng.below(2000)).map(|_| rng.next() as u8).collect(),
            1 => structured(&mut rng),
            2 => [structured(&mut rng), structured(&mut rng), b"\0\0\0\n".to_vec()].concat(),
            3 => vec![b'['; 100_000],
            4 => {
                let mut v = vec![b'a'; 1_048_576];
                v.extend(b"\r\n");
                v
            }
            _ => [&b"{\"id\":1,\"method\":\"get_img_thumbnail\",\"params\":{\"name\":\""[..], &[0xff, 0xfe, 0xc0][..], &b"\"}}\r\n"[..]].concat(),
        };
        let _ = s.write_all(&data);
        let mut sink = [0u8; 4096];
        for _ in 0..8 {
            if s.read(&mut sink).map(|n| n == 0).unwrap_or(true) {
                break;
            }
        }
    }
    // after all of it a valid request still answers
    let mut s = connect(&r);
    let (_, p) = ask(&mut s, r#"{"id":1,"method":"test_connection"}"#);
    assert_eq!(p, b"server connected!");
    assert_eq!(panic_count(), 0, "a thread panicked; in a release build (panic = abort) that ends the daemon");
}
