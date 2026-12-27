//! Serves media by ID: `photo://localhost/{thumb|full|video}/{generation}/{id}`.

use std::{
    borrow::Cow,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use photogrouper_core::companion::is_video;
use photogrouper_infra::thumbnails::thumbnail;
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder, http};

use crate::{App, lock};

const THUMBNAIL_SIZE: u32 = 256;
const PREVIEW_SIZE: u32 = 4096;
/// The most video sent in one answer; the player asks for the rest.
const CHUNK: u64 = 4 * 1024 * 1024;

pub fn serve<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = context.app_handle().clone();
    let path = request.uri().path().to_string();
    let range = request
        .headers()
        .get(http::header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    tauri::async_runtime::spawn_blocking(move || {
        if path.starts_with("/video/") {
            return responder.respond(video(&app.state::<App>(), &path, range.as_deref()));
        }
        let (status, mime, body) = match image(&app.state::<App>(), &path) {
            Some((mime, body)) => (200, mime, body),
            None => (404, "text/plain", Vec::new()),
        };
        let response = http::Response::builder()
            .status(status)
            .header(http::header::CONTENT_TYPE, mime)
            .body(Cow::<[u8]>::Owned(body))
            .expect("static headers are valid");
        responder.respond(response);
    });
}

/// The file behind a URL, and whether it is online only.
pub(crate) fn locate(state: &App, path: &str) -> Option<(String, PathBuf, bool)> {
    let mut parts = path.trim_start_matches('/').split('/');
    let (kind, generation, id) = (parts.next()?, parts.next()?, parts.next()?);
    let (generation, id): (u32, usize) = (generation.parse().ok()?, id.parse().ok()?);

    // Copy what is needed and release the lock before touching the disk.
    let guard = lock(&state.open);
    let open = guard.as_ref().filter(|o| o.generation == generation)?;
    let photo = open.board.photos().get(id)?;
    let mut file = open.root.clone();
    file.extend(photo.relative_path.split('/'));
    Some((kind.to_string(), file, photo.online_only))
}

/// The video behind an ID, unless playing it would download it.
pub fn video_file(state: &App, generation: u32, id: u32) -> Option<PathBuf> {
    let (_, file, online_only) = locate(state, &format!("video/{generation}/{id}"))?;
    (!online_only && is_video(&file.to_string_lossy())).then_some(file)
}

/// `bytes=from-to`, with either end optional, as a first and last offset.
pub(crate) fn span(range: Option<&str>, length: u64) -> Option<(u64, u64)> {
    let last = length.checked_sub(1)?;
    let (from, to) = range
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.split_once('-'))
        .unwrap_or(("0", ""));
    let (from, to) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(from), to) => (from, to.unwrap_or(last)),
        // `-n` means the final n bytes.
        (Err(_), Ok(n)) => (length.saturating_sub(n), last),
        _ => return None,
    };
    let to = to.min(last).min(from.saturating_add(CHUNK - 1));
    (from <= to).then_some((from, to))
}

fn read_span(file: &Path, from: u64, to: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(file)?;
    file.seek(SeekFrom::Start(from))?;
    let mut body = Vec::new();
    file.take(to - from + 1).read_to_end(&mut body)?;
    Ok(body)
}

pub(crate) fn video(
    state: &App,
    path: &str,
    range: Option<&str>,
) -> http::Response<Cow<'static, [u8]>> {
    let part = || {
        let mut parts = path.trim_start_matches('/').split('/').skip(1);
        let (generation, id) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let file = video_file(state, generation, id)?;
        let length = fs::metadata(&file).ok()?.len();
        let (from, to) = span(range, length)?;
        Some((read_span(&file, from, to).ok()?, from, to, length))
    };
    let response = match part() {
        Some((body, from, to, length)) => http::Response::builder()
            .status(206)
            // QuickTime files play when offered as MP4.
            .header(http::header::CONTENT_TYPE, "video/mp4")
            .header(http::header::ACCEPT_RANGES, "bytes")
            .header(
                http::header::CONTENT_RANGE,
                format!("bytes {from}-{to}/{length}"),
            )
            .body(Cow::Owned(body)),
        None => http::Response::builder()
            .status(404)
            .body(Cow::Borrowed(&[][..])),
    };
    response.expect("headers are valid")
}

pub(crate) fn image(state: &App, path: &str) -> Option<(&'static str, Vec<u8>)> {
    let (kind, file, online_only) = locate(state, path)?;
    let cache = state.data.join("thumbs");
    match kind.as_str() {
        "thumb" => thumbnail(&cache, &file, THUMBNAIL_SIZE, online_only)
            .ok()
            .map(|b| ("image/jpeg", b)),
        "full" => {
            let extension = file.extension()?.to_string_lossy().to_ascii_lowercase();
            let direct = match extension.as_str() {
                "jpg" | "jpeg" => Some("image/jpeg"),
                "png" => Some("image/png"),
                _ => None,
            };
            match direct {
                // Never download a file just to show it.
                Some(mime) if !online_only => fs::read(&file).ok().map(|b| (mime, b)),
                _ => thumbnail(&cache, &file, PREVIEW_SIZE, online_only)
                    .ok()
                    .map(|b| ("image/jpeg", b)),
            }
        }
        _ => None,
    }
}
