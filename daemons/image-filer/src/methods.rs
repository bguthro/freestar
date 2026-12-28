// SPDX-License-Identifier: GPL-3.0-or-later
//! The nine 4801 methods, in terms of the store, the host and the image code. Behavior and texts are those
//! observed on the stock imager (`docs/validation/image-filer-reference.md`).
use crate::config::{self, ThumbPolicy};
use crate::logs::{self, Sources};
use crate::protocol::{self, Parsed, ReplyKind, Request};
use crate::store::Store;
use crate::{avi, fits, imaging, zip};
use std::fs::File;
use std::io::{self, Read, Seek};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

pub struct Env {
    pub store: Store,
    pub config_path: PathBuf,
    pub sources: Box<dyn Sources + Send + Sync>,
}

pub enum Body {
    Bytes(Vec<u8>),
    /// `len` bytes from the file's current position, streamed by the server.
    File { file: File, len: u64 },
}

impl Body {
    /// The whole body in memory (tests, small replies).
    pub fn read_all(self) -> io::Result<Vec<u8>> {
        match self {
            Body::Bytes(b) => Ok(b),
            Body::File { file, len } => {
                let mut v = Vec::new();
                file.take(len).read_to_end(&mut v)?;
                Ok(v)
            }
        }
    }
}

pub struct Response {
    pub header: [u8; 80],
    pub body: Body,
}

/// Largest payload of one reply; a client reads the rest with `offset`.
pub const MAX_REPLY: u64 = 64 * 1024 * 1024;

const FRAME_TYPES: [&str; 4] = ["light", "dark", "bias", "flat"];

fn text(kind: ReplyKind, id: i64, text: &str) -> Response {
    let b = text.as_bytes();
    let header = protocol::encode_header(kind, b.len() as u32, b.first().copied().unwrap_or(0), b.last().copied().unwrap_or(0), id, 0, 0);
    Response { header, body: Body::Bytes(b.to_vec()) }
}

fn err(id: i64, t: &str) -> Response {
    text(ReplyKind::TextError, id, t)
}

fn bytes(kind: ReplyKind, id: i64, data: Vec<u8>) -> Response {
    let header = protocol::encode_header(kind, data.len() as u32, data.first().copied().unwrap_or(0), data.last().copied().unwrap_or(0), id, 0, 0);
    Response { header, body: Body::Bytes(data) }
}

/// Stream `path` from `offset`, clamped to [`MAX_REPLY`]. `None` when the file cannot be opened as a regular file.
fn file_reply(env: &Env, kind: ReplyKind, id: i64, path: &Path, offset: u64) -> Option<Response> {
    let (file, remaining) = env.store.open_range(path, offset).ok()?;
    let len = remaining.min(MAX_REPLY);
    // Where `open_range` left the file; not `len - remaining`, which a file still being written could skew.
    let start = (&file).stream_position().ok()?;
    let (mut first, mut last) = (0u8, 0u8);
    if len > 0 {
        let mut b = [0u8];
        file.read_exact_at(&mut b, start).ok()?;
        first = b[0];
        file.read_exact_at(&mut b, start + len - 1).ok()?;
        last = b[0];
    }
    let header = protocol::encode_header(kind, len as u32, first, last, id, 0, 0);
    Some(Response { header, body: Body::File { file, len } })
}

fn is_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension().map(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x))).unwrap_or(false)
}

fn zip_reply(id: i64, entries: &[(String, Vec<u8>)]) -> Response {
    let refs: Vec<(&str, &[u8])> = entries.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let z = zip::build(&refs);
    if z.len() as u64 > MAX_REPLY {
        return err(id, protocol::text::FAIL_TO_OPERATE);
    }
    bytes(ReplyKind::File { compressed: true }, id, z)
}

fn thumbnail(env: &Env, id: i64, name: &Option<String>) -> Response {
    let Some(name) = name else { return err(id, protocol::text::EXPECTED_STRING) };
    let Ok(path) = env.store.resolve(name) else { return err(id, protocol::text::FILE_NOT_EXIST) };
    let Some(thn) = env.store.thumbnail_for(&path) else { return err(id, protocol::text::NO_IMAGE) };
    // the thumbnail itself may be a link: it has to resolve inside the store too
    let Some(thn) = thn.to_str().and_then(|t| env.store.resolve(t).ok()) else { return err(id, protocol::text::FILE_NOT_EXIST) };
    file_reply(env, ReplyKind::Jpeg, id, &thn, 0).unwrap_or_else(|| err(id, protocol::text::FILE_NOT_EXIST))
}

fn is_fits(path: &Path) -> bool {
    is_ext(path, &["fit", "fits", "fts"])
}

/// `get_img_file` of a FITS file: stock sends the pixels from `offset`, not the file.
fn fits_pixels(env: &Env, id: i64, path: &Path, offset: u64) -> Response {
    let _guard = imaging::convert_lock();
    let Ok((file, len)) = env.store.open_range(path, 0) else { return err(id, protocol::text::FILE_NOT_EXIST) };
    if len > imaging::MAX_INPUT as u64 {
        return err(id, protocol::text::FIT_FAILED);
    }
    let mut p = match fits::pixels(&mut file.take(len), len) {
        Ok(p) => p,
        Err(fits::PixelError::Open) => return err(id, protocol::text::OPEN_FILE_FAILED),
        Err(fits::PixelError::Read) => return err(id, protocol::text::FIT_FAILED),
    };
    // shortcut: the file is decoded again for every offset; cache the pixels if a client is seen reading in pieces.
    p.data.drain(..offset.min(p.data.len() as u64) as usize);
    let mut header = protocol::encode_header(
        ReplyKind::Pixels { color: p.color },
        p.data.len() as u32,
        p.data.first().copied().unwrap_or(0),
        p.data.last().copied().unwrap_or(0),
        id,
        p.width as u16,
        p.height as u16,
    );
    header[27] = p.bayer as u8;
    Response { header, body: Body::Bytes(p.data) }
}

fn img_file(env: &Env, id: i64, name: &Option<String>, offset: i64) -> Response {
    let Some(name) = name else { return err(id, protocol::text::EXPECTED_STRING) };
    let Ok(path) = env.store.resolve(name) else { return err(id, protocol::text::FILE_NOT_EXIST) };
    if is_fits(&path) {
        return fits_pixels(env, id, &path, offset.max(0) as u64);
    }
    let kind = if is_ext(&path, &["jpg", "jpeg"]) { ReplyKind::Jpeg } else { ReplyKind::File { compressed: false } };
    file_reply(env, kind, id, &path, offset.max(0) as u64).unwrap_or_else(|| err(id, protocol::text::FILE_NOT_EXIST))
}

fn fits_file(env: &Env, id: i64, name: &Option<String>, compress: bool) -> Response {
    let Some(name) = name else { return err(id, protocol::text::EXPECTED_STRING) };
    let Ok(path) = env.store.resolve(name) else { return err(id, protocol::text::OPEN_FILE_FAILED) };
    if !compress {
        return file_reply(env, ReplyKind::File { compressed: false }, id, &path, 0).unwrap_or_else(|| err(id, protocol::text::OPEN_FILE_FAILED));
    }
    // The whole file is held in memory to compress it: one at a time, like a conversion.
    let _guard = imaging::convert_lock();
    let Ok((file, len)) = env.store.open_range(&path, 0) else { return err(id, protocol::text::OPEN_FILE_FAILED) };
    if len > imaging::MAX_INPUT as u64 {
        return err(id, protocol::text::FAIL_TO_OPERATE);
    }
    let mut data = Vec::with_capacity(len as usize);
    if file.take(len).read_to_end(&mut data).is_err() {
        return err(id, protocol::text::OPEN_FILE_FAILED);
    }
    let base = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    zip_reply(id, &[(base, data)])
}

fn jpg_of(env: &Env, id: i64, name: &Option<String>) -> Response {
    let Some(name) = name else { return err(id, protocol::text::EXPECTED_STRING) };
    let Ok(path) = env.store.resolve(name) else { return err(id, protocol::text::FILE_NOT_EXIST) };
    let is_fits = is_fits(&path);
    if !is_fits && !is_ext(&path, &["avi"]) {
        return err(id, protocol::text::INVALID_PARAMS);
    }
    let fail = || err(id, protocol::text::FAIL_TO_OPERATE);
    let _guard = imaging::convert_lock();
    let Ok((file, len)) = env.store.open_range(&path, 0) else { return err(id, protocol::text::FILE_NOT_EXIST) };
    if len > imaging::MAX_INPUT as u64 {
        return fail();
    }
    let bayer = is_fits && fits::has_bayer(&mut &file, len);
    if (&file).rewind().is_err() {
        return fail();
    }
    let image = if is_fits {
        // Streamed: a file whose header is wrong or promises more than it holds is refused after one block.
        fits::read_from(&mut file.take(len), len)
    } else {
        let mut data = Vec::with_capacity(len as usize);
        if file.take(len).read_to_end(&mut data).is_err() {
            return fail();
        }
        avi::first_frame(&data)
    };
    let Ok(image) = image else { return fail() };
    // A FITS file gets its stored thumbnail the first time it is converted, unless the owner turned that off.
    let thumbnail = is_fits && config::read(&env.config_path).thumbnails == ThumbPolicy::Write && !Store::thumbnail_path(&path).exists();
    let sizes = [(None, imaging::QUALITY_FULL), (Some(imaging::THUMB_LONG_EDGE), imaging::QUALITY_THUMB)];
    let Ok(mut jpegs) = imaging::to_jpegs(&image, &sizes[..1 + usize::from(thumbnail)]) else { return fail() };
    if let Some(thn) = jpegs.get(1) {
        if env.store.write_thumbnail(&path, thn).is_err() {
            crate::warn_once("thumbnail-write", "could not write a thumbnail beside a FITS file; continuing without");
        }
    }
    let jpeg = jpegs.swap_remove(0);
    let mut reply = bytes(ReplyKind::Jpeg, id, jpeg);
    reply.header[27] = bayer as u8;
    reply
}

/// Answer one parsed request. Never panics on any input.
pub fn handle(env: &Env, parsed: &Parsed) -> Response {
    let id = parsed.id;
    match &parsed.request {
        Request::TestConnection => text(ReplyKind::TextOk, id, protocol::text::SERVER_CONNECTED),
        Request::GetImgThumbnail { name } => thumbnail(env, id, name),
        Request::GetImgFileInJpg { name } => jpg_of(env, id, name),
        Request::GetImgFile { name, offset } => img_file(env, id, name, *offset),
        Request::GetFitsFile { name, compress } => fits_file(env, id, name, *compress),
        Request::GetServerLog => {
            // Built in memory (journal output and every stock log): one at a time, like a conversion.
            let _guard = imaging::convert_lock();
            zip_reply(id, &logs::collect(env.sources.as_ref()))
        }
        Request::GetUserLog => {
            if !env.store.root().join("log").is_dir() {
                return err(id, protocol::text::OPEN_FILE_FAILED);
            }
            let _guard = imaging::convert_lock();
            zip_reply(id, &logs::autorun(env.store.root()))
        }
        Request::GetBatchStackThumbnail { frame_type } => match frame_type {
            Some(t) if !FRAME_TYPES.contains(&t.as_str()) => err(id, protocol::text::FAIL_TO_OPERATE),
            _ => err(id, protocol::text::NO_IMAGE),
        },
        Request::GetImgPageThumbnail { page } => match page {
            Some(_) => err(id, protocol::text::OUT_OF_LIMIT),
            None => err(id, protocol::text::EXPECTED_INT),
        },
    }
}

#[cfg(test)]
#[path = "methods_tests.rs"]
mod tests;
