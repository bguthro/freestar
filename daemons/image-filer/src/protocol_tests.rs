use super::*;

fn lines(r: &mut LineReader, b: &[u8]) -> Vec<String> {
    r.feed(b).into_iter().map(|l| String::from_utf8(l).unwrap()).collect()
}

#[test]
fn lines_split_on_cr_lf_or_crlf() {
    let mut r = LineReader::new();
    assert_eq!(lines(&mut r, b"aaaaa\rbbbbb\ncccccc\r\ndddddd\n"), ["aaaaa", "bbbbb", "cccccc", "dddddd"]);
}

#[test]
fn short_lines_dropped() {
    let mut r = LineReader::new();
    assert_eq!(lines(&mut r, b"abcd\n\n\r\nabcde\n"), ["abcde"]);
}

#[test]
fn partial_line_kept_across_feeds() {
    let mut r = LineReader::new();
    assert!(lines(&mut r, b"hello wo").is_empty());
    assert_eq!(lines(&mut r, b"rld\n"), ["hello world"]);
}

#[test]
fn unterminated_input_is_never_a_line() {
    let mut r = LineReader::new();
    assert!(lines(&mut r, b"no terminator here").is_empty());
}

#[test]
fn buffer_capped_and_resynchronises() {
    let mut r = LineReader::new();
    let big = vec![b'a'; 70 * 1024];
    assert!(r.feed(&big).is_empty());
    // the rest of the oversized line is discarded up to its terminator, then a good line passes
    assert_eq!(lines(&mut r, b"zzz\nthe next line\n"), ["the next line"]);
}

fn req(line: &str) -> Result<Parsed, Rejected> {
    parse(line.as_bytes())
}

#[test]
fn parses_object_and_array_params() {
    let a = req(r#"{"id":7,"method":"get_img_file","params":{"name":"MyWorks/x.fit","offset":5}}"#).unwrap();
    assert_eq!(a, Parsed { id: 7, request: Request::GetImgFile { name: Some("MyWorks/x.fit".into()), offset: 5 } });
    let b = req(r#"{"id":7,"method":"get_img_file","params":["MyWorks/x.fit",5]}"#).unwrap();
    assert_eq!(a, b);
    let c = req(r#"{"id":1,"method":"get_img_thumbnail","params":["MyWorks/x.mp4"]}"#).unwrap();
    assert_eq!(c.request, Request::GetImgThumbnail { name: Some("MyWorks/x.mp4".into()) });
    let d = req(r#"{"id":2,"method":"get_img_page_thumbnail","params":[3]}"#).unwrap();
    assert_eq!(d.request, Request::GetImgPageThumbnail { page: Some(3) });
}

#[test]
fn missing_or_wrong_typed_params_become_none_or_defaults() {
    let a = req(r#"{"id":1,"method":"get_img_file_in_jpg"}"#).unwrap();
    assert_eq!(a.request, Request::GetImgFileInJpg { name: None });
    let b = req(r#"{"id":1,"method":"get_img_file_in_jpg","params":{"name":5}}"#).unwrap();
    assert_eq!(b.request, Request::GetImgFileInJpg { name: None });
    let c = req(r#"{"id":1,"method":"get_img_file","params":{"name":"a","offset":"x"}}"#).unwrap();
    assert_eq!(c.request, Request::GetImgFile { name: Some("a".into()), offset: 0 });
    let d = req(r#"{"id":1,"method":"get_img_page_thumbnail","params":{"page":"1"}}"#).unwrap();
    assert_eq!(d.request, Request::GetImgPageThumbnail { page: None });
    let e = req(r#"{"id":1,"method":"get_batch_stack_thumbnail","params":"x"}"#).unwrap();
    assert_eq!(e.request, Request::GetBatchStackThumbnail { frame_type: None });
    let f = req(r#"{"id":1,"method":"get_batch_stack_thumbnail","params":{"frame_type":"dark"}}"#).unwrap();
    assert_eq!(f.request, Request::GetBatchStackThumbnail { frame_type: Some("dark".into()) });
}

#[test]
fn compress_defaults_true_and_takes_bool_or_integer() {
    let get = |p: &str| match req(&format!(r#"{{"id":1,"method":"get_fits_file","params":{p}}}"#)).unwrap().request {
        Request::GetFitsFile { compress, .. } => compress,
        other => panic!("{other:?}"),
    };
    assert!(get(r#"{"name":"a"}"#));
    assert!(!get(r#"{"name":"a","compress":false}"#));
    assert!(!get(r#"{"name":"a","compress":0}"#));
    assert!(get(r#"{"name":"a","compress":1}"#));
    assert!(get(r#"{"name":"a","compress":"no"}"#));
    assert!(!get(r#"["a",false]"#));
}

#[test]
fn unknown_method_text_and_id() {
    assert_eq!(
        req(r#"{"id":33,"method":"nope"}"#),
        Err(Rejected::Error { id: 33, text: text::UNKNOWN_METHOD })
    );
    // case matters; a 4800-only method is unknown here
    assert!(matches!(req(r#"{"id":1,"method":"Test_Connection"}"#), Err(Rejected::Error { text: text::UNKNOWN_METHOD, .. })));
    assert!(matches!(req(r#"{"id":1,"method":"begin_streaming"}"#), Err(Rejected::Error { text: text::UNKNOWN_METHOD, .. })));
}

#[test]
fn malformed_texts_have_id_zero() {
    let id0 = |t| Err(Rejected::Error { id: 0, text: t });
    assert_eq!(req("this is not json"), id0(text::CANT_PARSE));
    assert_eq!(req("[1,2,3]"), id0(text::CANT_PARSE));
    assert_eq!(parse(&[0xff, 0xfe, 0x00]), id0(text::CANT_PARSE));
    assert_eq!(req(r#"{"method":"test_connection"}"#), id0(text::CANT_FIND_ID));
    assert_eq!(req(r#"{"id":36}"#), id0(text::CANT_FIND_METHOD));
    assert_eq!(req(r#"{"id":35,"method":7}"#), id0(text::CANT_FIND_METHOD));
    assert_eq!(req(r#"{"id":"abc","method":"test_connection"}"#), id0(text::INVALID_ID_TYPE));
    assert_eq!(req(r#"{"id":1.5,"method":"test_connection"}"#), id0(text::INVALID_ID_TYPE));
}

#[test]
fn deeply_nested_json_is_just_unparseable() {
    let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
    assert_eq!(req(&deep), Err(Rejected::Error { id: 0, text: text::CANT_PARSE }));
}

#[test]
fn header_layout_is_exact() {
    let h = encode_header(ReplyKind::Jpeg, 11013, 0xff, 0xd9, 258, 0, 0);
    let mut want = [0u8; 80];
    want[..16].copy_from_slice(&[0x03, 0xC3, 0, 2, 0, 80, 0, 0, 0x2B, 0x05, 0xff, 0xd9, 0, 4, 2, 2]);
    want[24..26].copy_from_slice(&1000u16.to_be_bytes());
    want[28..30].copy_from_slice(&1i16.to_be_bytes());
    assert_eq!(h, want);
}

#[test]
fn file_replies_carry_image_id_minus_one_and_text_replies_zero() {
    let f = encode_header(ReplyKind::File { compressed: true }, 10585, 80, 0, 18, 0, 0);
    assert_eq!((f[13], f[14], f[15]), (6, 3, 18));
    assert_eq!(&f[24..26], &1000u16.to_be_bytes());
    assert_eq!(&f[28..30], &(-1i16).to_be_bytes());
    let p = encode_header(ReplyKind::File { compressed: false }, 1, 0, 0, 1, 0, 0);
    assert_eq!(p[14], 2);
    let t = encode_header(ReplyKind::TextError, 5, b'a', b'b', 9, 0, 0);
    assert_eq!((t[13], t[14]), (0, 1));
    assert_eq!(&t[24..26], &[0, 0]);
    assert_eq!(&t[28..30], &[0, 0]);
}

#[test]
fn id_byte_is_the_low_byte_of_the_id() {
    assert_eq!(encode_header(ReplyKind::TextOk, 0, 0, 0, 0x1234, 0, 0)[15], 0x34);
    assert_eq!(encode_header(ReplyKind::TextOk, 0, 0, 0, -1, 0, 0)[15], 0xff);
}

#[test]
fn text_reply_roundtrip_matches_the_observed_header() {
    let r = text_reply(ReplyKind::TextOk, 1, text::SERVER_CONNECTED);
    assert_eq!(r.len(), 80 + 17);
    assert_eq!(&r[..2], &[0x03, 0xC3]);
    assert_eq!(&r[6..10], &17u32.to_be_bytes());
    assert_eq!((r[10], r[11]), (b's', b'!')); // observed 115 and 33
    assert_eq!(&r[80..], b"server connected!");
}

#[test]
fn empty_payload_has_zero_bytes_10_and_11() {
    let h = encode_header(ReplyKind::Jpeg, 0, 9, 9, 13, 0, 0);
    assert_eq!((h[6..10].to_vec(), h[10], h[11]), (vec![0, 0, 0, 0], 0, 0));
}
