//! The files of the built frontend and the handler that serves them.

use std::borrow::Cow;

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

/// The text of the response and the log line when the frontend is not embedded.
pub(crate) const MISSING_FRONTEND: &str =
    "the frontend is not embedded: run pnpm --dir gui build and rebuild";

/// The file that the server gives for `/` and for every client route.
const INDEX: &str = "index.html";

/// The cache rule for files with a content hash in the name. Vite puts them in `assets/`.
const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// The cache rule for all other files. The browser checks the `ETag` before each use.
const CACHE_REVALIDATE: &str = "no-cache";

/// The built frontend. Release builds embed the files. Debug builds read them from the disk.
/// The embed is empty when `gui/dist` does not exist.
#[derive(RustEmbed)]
#[folder = "../../gui/dist"]
#[allow_missing = true]
pub(crate) struct Frontend;

/// One file of the frontend with the values of its response headers.
#[derive(Debug)]
pub(crate) struct Asset {
    body: Cow<'static, [u8]>,
    content_type: String,
    etag: String,
}

/// A function that finds a frontend file by its path without the leading slash.
pub(crate) type AssetLookup = fn(&str) -> Option<Asset>;

/// Find the file `path` in the embed `E`.
pub(crate) fn embedded_asset<E: RustEmbed>(path: &str) -> Option<Asset> {
    let file = E::get(path)?;
    Some(Asset {
        content_type: file.metadata.mimetype().to_owned(),
        etag: strong_etag(&file.metadata.sha256_hash()),
        body: file.data,
    })
}

/// Return true when the embedded frontend has its `index.html`.
pub(crate) fn frontend_is_embedded() -> bool {
    Frontend::get(INDEX).is_some()
}

/// Answer a request for a frontend path.
/// The handler gives the file of the path, else `index.html`, else `503` with a hint.
pub(crate) fn serve_asset(lookup: AssetLookup, uri: &Uri, headers: &HeaderMap) -> Response {
    let requested = match uri.path().trim_start_matches('/') {
        "" => INDEX,
        path => path,
    };
    let found = lookup(requested)
        .map(|asset| (requested, asset))
        .or_else(|| lookup(INDEX).map(|asset| (INDEX, asset)));
    let Some((path, asset)) = found else {
        return (StatusCode::SERVICE_UNAVAILABLE, MISSING_FRONTEND).into_response();
    };
    let cache_control = cache_control(path);
    let if_none_match = headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok());
    if if_none_match.is_some_and(|tags| etag_matches(tags, &asset.etag)) {
        let headers = [
            (ETAG, asset.etag),
            (CACHE_CONTROL, cache_control.to_owned()),
        ];
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }
    let headers = [
        (CONTENT_TYPE, asset.content_type),
        (ETAG, asset.etag),
        (CACHE_CONTROL, cache_control.to_owned()),
    ];
    (StatusCode::OK, headers, asset.body).into_response()
}

/// Return the `Cache-Control` value for a file path without the leading slash.
fn cache_control(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        CACHE_IMMUTABLE
    } else {
        CACHE_REVALIDATE
    }
}

/// Make a strong `ETag` value: the hash as lowercase hex in double quotes.
fn strong_etag(hash: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut etag = String::with_capacity(hash.len() * 2 + 2);
    etag.push('"');
    for byte in hash {
        etag.push(char::from(HEX[usize::from(byte >> 4)]));
        etag.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    etag.push('"');
    etag
}

/// Return true when an `If-None-Match` value matches `etag`.
/// The value is `*` or a list of tags. The weak prefix `W/` is ignored (weak comparison, RFC 9110).
fn etag_matches(if_none_match: &str, etag: &str) -> bool {
    if_none_match.split(',').map(str::trim).any(|tag| {
        let opaque = tag.strip_prefix("W/").unwrap_or(tag);
        tag == "*" || opaque == etag
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strong_etag_is_quoted_lowercase_hex() {
        assert_eq!(strong_etag(&[0x00, 0x0f, 0xa5, 0xff]), "\"000fa5ff\"");
    }

    #[test]
    fn etag_matches_a_tag_in_a_list() {
        assert!(etag_matches("\"one\", \"abc\" ,\"two\"", "\"abc\""));
    }

    #[test]
    fn etag_matches_the_wildcard() {
        assert!(etag_matches("*", "\"abc\""));
    }

    #[test]
    fn etag_matches_the_weak_form_of_the_tag() {
        assert!(etag_matches("W/\"abc\"", "\"abc\""));
    }

    #[test]
    fn etag_does_not_match_an_unquoted_tag() {
        assert!(!etag_matches("abc", "\"abc\""));
    }

    #[test]
    fn files_in_assets_are_immutable_and_other_files_revalidate() {
        assert_eq!(cache_control("assets/index-1a2b.js"), CACHE_IMMUTABLE);
        assert_eq!(cache_control("index.html"), CACHE_REVALIDATE);
        assert_eq!(cache_control("favicon.svg"), CACHE_REVALIDATE);
        assert_eq!(cache_control("assetsfile.js"), CACHE_REVALIDATE);
    }
}
