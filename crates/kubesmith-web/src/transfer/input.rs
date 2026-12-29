//! Read a complete bounded request before submitting a transfer.

use std::fmt;
use std::future::poll_fn;
use std::pin::Pin;

use axum::body::{Body, HttpBody};
use axum::extract::Request;
use axum::http::header::{CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{Cluster, ContextEditor, Route, Transfer, User, YamlEditor};
use Rejection::{Invalid, TooLarge};

const FILE: usize = kubesmith_core::discovery::DEFAULT_SIZE_LIMIT as usize;
const JSON: usize = 8 * 1024;
const FRAMING: usize = 16 * 1024;

pub(super) enum Rejection {
    Invalid,
    TooLarge,
}

pub(super) async fn decode(route: Route, request: Request) -> Result<Transfer, Rejection> {
    let (parts, body) = request.into_parts();
    let headers = &parts.headers;
    if parts.uri.query().is_some() || headers.contains_key(CONTENT_ENCODING) {
        return Err(Invalid);
    }
    let limit = match route {
        Route::Cluster(Cluster::Apply)
        | Route::Context(ContextEditor::Apply)
        | Route::Yaml(YamlEditor::Review | YamlEditor::Apply)
        | Route::User(User::Apply | User::Preset) => 8 * 1024 * 1024,
        Route::Catalog | Route::User(User::Presets) => 0,
        Route::Cluster(_) | Route::Context(_) | Route::User(_) => JSON,
        Route::Yaml(_) => JSON,
        Route::Upload => FILE + FRAMING,
        Route::Download | Route::Remove | Route::Open | Route::Review | Route::Save => JSON,
    };
    let length = header(headers, CONTENT_LENGTH)?
        .map(|s| {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Invalid);
            }
            s.parse::<usize>().map_err(|_| TooLarge)
        })
        .transpose()?;
    if length.is_some_and(|n| n > limit) {
        return Err(TooLarge);
    }

    let mut input = Input {
        body,
        limit,
        length,
        buffer: Vec::new(),
        offset: 0,
    };
    if matches!(route, Route::Catalog | Route::User(User::Presets)) {
        input.finish().await?;
        return Ok(match route {
            Route::Catalog => Transfer::Catalog,
            _ => Transfer::User(User::Presets, Vec::new()),
        });
    }
    let media = header(headers, CONTENT_TYPE)?.ok_or(Invalid)?;
    if let Route::Upload = route {
        return input.upload(boundary(media).ok_or(Invalid)?).await;
    }
    if !media.eq_ignore_ascii_case("application/json") {
        return Err(Invalid);
    }
    let bytes = input.finish().await?;
    match route {
        Route::Cluster(operation) => Ok(Transfer::Cluster(operation, input.buffer)),
        Route::Context(operation) => Ok(Transfer::Context(operation, input.buffer)),
        Route::Yaml(operation) => Ok(Transfer::Yaml(operation, input.buffer)),
        Route::User(operation) => Ok(Transfer::User(operation, input.buffer)),
        Route::Remove => Ok(Transfer::Remove(json(bytes)?)),
        Route::Download => Ok(Transfer::Download(json(bytes)?)),
        Route::Open => Ok(Transfer::Open(json(bytes)?)),
        Route::Review => Ok(Transfer::Review(json(bytes)?)),
        Route::Save => Ok(Transfer::Save(json(bytes)?)),
        Route::Catalog | Route::Upload => Err(Invalid),
    }
}

fn header(headers: &HeaderMap, key: HeaderName) -> Result<Option<&str>, Rejection> {
    let mut values = headers.get_all(key).iter();
    let first = values.next();
    if values.next().is_some() {
        return Err(Invalid);
    }
    first.map(|v| v.to_str().map_err(|_| Invalid)).transpose()
}

fn json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Rejection> {
    // Decode the original bytes to detect duplicate keys. Require named objects and string modes.
    let result = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    let value: Value = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    for item in [&value, &value["acknowledgement"]] {
        if item.is_null() {
            continue;
        }
        if !item.is_object()
            || item.get("documentId").is_some_and(|v| !v.is_object())
            || item.get("mode").is_some_and(|v| !v.is_string())
        {
            return Err(Invalid);
        }
    }
    Ok(result)
}

pub(super) fn cluster<T: DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    // Decode the original bytes first to reject duplicate fields.
    let args = serde_json::from_slice(bytes).ok()?;
    named(&serde_json::from_slice(bytes).ok()?).then_some(args)
}

// Serde accepts positional structs and object tags for unit variants.
fn named(value: &Value) -> bool {
    match value {
        Value::Array(_) => false,
        Value::Object(fields) => fields.iter().all(|(key, item)| match key.as_str() {
            "effects" => item
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string)),
            "kind" => item.is_string(),
            _ => named(item),
        }),
        _ => true,
    }
}

struct Input {
    body: Body,
    limit: usize,
    length: Option<usize>,
    buffer: Vec<u8>,
    offset: usize,
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Input(<masked>)")
    }
}

impl Input {
    async fn receive(&mut self) -> Result<bool, Rejection> {
        let frame = poll_fn(|cx| Pin::new(&mut self.body).poll_frame(cx)).await;
        let Some(frame) = frame else {
            if self.length.is_some_and(|n| n != self.buffer.len()) {
                return Err(Invalid);
            }
            return Ok(false);
        };
        let chunk = frame
            .map_err(|_| Invalid)?
            .into_data()
            .map_err(|_| Invalid)?;
        if chunk.len() > self.limit - self.buffer.len() {
            return Err(TooLarge);
        }
        self.buffer.extend_from_slice(&chunk);
        Ok(true)
    }

    async fn finish(&mut self) -> Result<&[u8], Rejection> {
        while self.receive().await? {}
        Ok(&self.buffer[self.offset..])
    }

    async fn until(&mut self, marker: &[u8], limit: usize) -> Result<&[u8], Rejection> {
        let start = self.offset;
        let mut scan = start;
        loop {
            // Keep a partial delimiter for the next frame.
            while let Some(&next) = self.buffer.get(scan) {
                if next == marker[0] {
                    let remaining = &self.buffer[scan..];
                    if remaining.starts_with(marker) {
                        self.offset = scan + marker.len();
                        return Ok(&self.buffer[start..scan]);
                    }
                    if marker.starts_with(remaining) {
                        break;
                    }
                }
                scan += 1;
                if scan - start > limit {
                    return Err(TooLarge);
                }
            }
            if !self.receive().await? {
                return Err(Invalid);
            }
        }
    }

    async fn upload(&mut self, boundary: &str) -> Result<Transfer, Rejection> {
        let marker = format!("\r\n--{boundary}");
        let mut metadata = None;
        let mut file = None;
        for prefix in [&marker.as_bytes()[2..], &[]] {
            let headers = self
                .until(b"\r\n\r\n", FRAMING)
                .await?
                .strip_prefix(prefix)
                .and_then(|h| h.strip_prefix(b"\r\n"))
                .ok_or(Invalid)?;
            match field(headers)? {
                Field::Metadata if metadata.is_none() => {
                    metadata = Some(json(self.until(marker.as_bytes(), JSON).await?)?);
                }
                Field::File if file.is_none() => {
                    let bytes = self.until(marker.as_bytes(), FILE).await?;
                    file = Some(bytes.to_vec());
                }
                _ => return Err(Invalid),
            }
        }
        match self.finish().await? {
            b"--" | b"--\r\n" => Ok(Transfer::Upload(
                metadata.ok_or(Invalid)?,
                file.ok_or(Invalid)?,
            )),
            _ => Err(Invalid),
        }
    }
}

fn boundary(media: &str) -> Option<&str> {
    let (kind, parameter) = media.split_once(';')?;
    let (name, value) = parameter.trim().split_once('=')?;
    if !kind.trim().eq_ignore_ascii_case("multipart/form-data")
        || !name.trim().eq_ignore_ascii_case("boundary")
    {
        return None;
    }
    let value = value.trim();
    let boundary = match value.strip_prefix('"') {
        Some(quoted) => quoted.strip_suffix('"')?,
        None => value,
    };
    (matches!(boundary.len(), 1..=70)
        && boundary
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"'()+_,-./:=?".contains(&b)))
    .then_some(boundary)
}

fn media_type(value: &str) -> bool {
    let value = match value.split_once(';') {
        Some((kind, charset)) if charset.trim().eq_ignore_ascii_case("charset=utf-8") => {
            kind.trim()
        }
        Some(_) => return false,
        None => value,
    };
    let token = |text: &str| {
        !text.is_empty()
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    value
        .split_once('/')
        .is_some_and(|(kind, subtype)| token(kind) && token(subtype))
}

enum Field {
    Metadata,
    File,
}

fn field(headers: &[u8]) -> Result<Field, Rejection> {
    let mut disposition = None;
    let mut has_type = false;
    for header in std::str::from_utf8(headers)
        .map_err(|_| Invalid)?
        .split("\r\n")
    {
        let (key, value) = header.split_once(':').ok_or(Invalid)?;
        if value.is_empty() || value.bytes().any(|b| !matches!(b, b' '..=b'~')) {
            return Err(Invalid);
        }
        if key.eq_ignore_ascii_case("Content-Disposition") && disposition.is_none() {
            disposition = Some(value.trim());
        } else if key.eq_ignore_ascii_case("Content-Type") && !has_type && media_type(value.trim())
        {
            has_type = true;
        } else {
            return Err(Invalid);
        }
    }

    let mut params = disposition.ok_or(Invalid)?.split(';').map(str::trim);
    if params.next() != Some("form-data") {
        return Err(Invalid);
    }
    let mut name = None;
    let mut file = false;
    for param in params {
        let (key, value) = param.split_once('=').ok_or(Invalid)?;
        match key {
            "name" if name.is_none() => name = Some(value),
            "filename" if !file && value == "\"upload.bin\"" => file = true,
            _ => return Err(Invalid),
        }
    }
    match (name, file) {
        (Some("\"metadata\""), false) => Ok(Field::Metadata),
        (Some("\"file\""), true) => Ok(Field::File),
        _ => Err(Invalid),
    }
}
