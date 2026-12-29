//! A PEM block scanner with the rules of Go `encoding/pem`.
//!
//! The scanner finds each `-----BEGIN <label>-----` … `-----END <label>-----` block and skips the
//! text between blocks, so a CA bundle with comment lines reads as Go reads it.

use std::fmt;

use zeroize::Zeroizing;

use super::base64::{Base64Error, decode_pem_body};

/// The text that starts a PEM boundary line.
const BEGIN: &[u8] = b"-----BEGIN ";
/// The text that starts a PEM end line.
const END: &[u8] = b"-----END ";
/// The text that ends a PEM boundary line.
const DASHES: &[u8] = b"-----";

/// One PEM block of an input.
///
/// `Debug` shows the label, the position and the length of the body, never the body.
#[derive(Clone, Copy)]
pub struct PemBlock<'a> {
    label: &'a str,
    line: usize,
    has_headers: bool,
    encrypted: bool,
    body: &'a [u8],
}

impl<'a> PemBlock<'a> {
    /// Return the label of the block, for example `CERTIFICATE`.
    pub fn label(&self) -> &'a str {
        self.label
    }

    /// Return the number of the `BEGIN` line of the block, starting at 1.
    pub fn line(&self) -> usize {
        self.line
    }

    /// Return true when the block has header lines (`Name: value`) before its body.
    pub fn has_headers(&self) -> bool {
        self.has_headers
    }

    /// Return true when a header marks the block as encrypted (`Proc-Type: 4,ENCRYPTED` or
    /// `DEK-Info`), as legacy OpenSSL writes encrypted keys.
    pub fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    /// Decode the body of the block. Spaces, tabs and line breaks are ignored.
    pub fn decode(&self) -> Result<Zeroizing<Vec<u8>>, Base64Error> {
        decode_pem_body(self.body)
    }
}

impl fmt::Debug for PemBlock<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PemBlock")
            .field("label", &self.label)
            .field("line", &self.line)
            .field("has_headers", &self.has_headers)
            .field("encrypted", &self.encrypted)
            .field("body_len", &self.body.len())
            .finish()
    }
}

/// Return true when `input` holds the text `-----BEGIN` anywhere.
pub fn has_pem_marker(input: &[u8]) -> bool {
    input
        .windows(BEGIN.len() - 1)
        .any(|window| window == &BEGIN[..BEGIN.len() - 1])
}

/// Return every complete PEM block of `input` in input order.
///
/// A block starts at a line `-----BEGIN <label>-----` and ends at the line
/// `-----END <label>-----`. Trailing spaces, tabs and CR of a line are ignored. A later `BEGIN`
/// line before the `END` line starts the block again. A block whose `END` line has another label,
/// or that has no `END` line, is not returned. Lines of the form `Name: value` directly after the
/// `BEGIN` line are headers.
pub fn blocks(input: &[u8]) -> Vec<PemBlock<'_>> {
    let mut found = Vec::new();
    let mut open: Option<OpenBlock<'_>> = None;
    let mut line_start = 0;
    for (index, raw) in input.split(|&byte| byte == b'\n').enumerate() {
        let next_line_start = (line_start + raw.len() + 1).min(input.len());
        let line = trim_line_end(raw);
        if let Some(label) = begin_label(line) {
            open = Some(OpenBlock {
                label,
                line: index + 1,
                in_headers: true,
                has_headers: false,
                encrypted: false,
                body_start: next_line_start,
            });
        } else if let Some(block) = open.as_mut() {
            if line.starts_with(END) {
                if end_label(line) == Some(block.label) {
                    found.push(PemBlock {
                        label: block.label,
                        line: block.line,
                        has_headers: block.has_headers,
                        encrypted: block.encrypted,
                        body: &input[block.body_start..line_start],
                    });
                }
                open = None;
            } else if block.in_headers {
                match header(line) {
                    Some((name, value)) => {
                        block.has_headers = true;
                        block.encrypted |= name == b"DEK-Info"
                            || (name == b"Proc-Type" && contains(value, b"ENCRYPTED"));
                        block.body_start = next_line_start;
                    }
                    None => block.in_headers = false,
                }
            }
        }
        line_start = next_line_start;
    }
    found
}

/// A block whose `END` line is not found yet.
struct OpenBlock<'a> {
    label: &'a str,
    line: usize,
    in_headers: bool,
    has_headers: bool,
    encrypted: bool,
    body_start: usize,
}

/// Return `line` without trailing spaces, tabs and CR.
pub(crate) fn trim_line_end(line: &[u8]) -> &[u8] {
    let end = line
        .iter()
        .rposition(|&byte| !matches!(byte, b' ' | b'\t' | b'\r'))
        .map_or(0, |position| position + 1);
    &line[..end]
}

/// Return the label of a `BEGIN` line.
fn begin_label(line: &[u8]) -> Option<&str> {
    boundary_label(line, BEGIN)
}

/// Return the label of an `END` line.
fn end_label(line: &[u8]) -> Option<&str> {
    boundary_label(line, END)
}

/// Return the text between `prefix` and the closing dashes of a boundary line.
fn boundary_label<'a>(line: &'a [u8], prefix: &[u8]) -> Option<&'a str> {
    let label = line.strip_prefix(prefix)?.strip_suffix(DASHES)?;
    std::str::from_utf8(label).ok()
}

/// Split a header line `Name: value` into the trimmed name and the trimmed value.
fn header(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let colon = line.iter().position(|&byte| byte == b':')?;
    Some((line[..colon].trim_ascii(), line[colon + 1..].trim_ascii()))
}

/// Return true when `text` holds `part`.
fn contains(text: &[u8], part: &[u8]) -> bool {
    text.windows(part.len()).any(|window| window == part)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNDLE: &str = "\
# A comment before the first block
-----BEGIN CERTIFICATE-----
PHJl
ZGFjdGVkPg==
-----END CERTIFICATE-----
text between blocks
-----BEGIN X509 CRL-----
AAAA
-----END X509 CRL-----

-----BEGIN CERTIFICATE-----\r
QUJD\r
-----END CERTIFICATE-----\r
trailing text
";

    #[test]
    fn text_between_blocks_is_skipped() {
        let found = blocks(BUNDLE.as_bytes());
        let labels: Vec<_> = found.iter().map(PemBlock::label).collect();
        assert_eq!(labels, ["CERTIFICATE", "X509 CRL", "CERTIFICATE"]);
        assert_eq!(found[0].decode().unwrap().as_slice(), b"<redacted>");
        assert_eq!(found[2].decode().unwrap().as_slice(), b"ABC");
    }

    #[test]
    fn blocks_report_their_begin_line() {
        let lines: Vec<_> = blocks(BUNDLE.as_bytes())
            .iter()
            .map(PemBlock::line)
            .collect();
        assert_eq!(lines, [2, 7, 11]);
    }

    #[test]
    fn a_block_at_the_end_without_a_final_line_break_is_found() {
        let text = b"-----BEGIN A-----\nQUJD\n-----END A-----";
        assert_eq!(blocks(text)[0].decode().unwrap().as_slice(), b"ABC");
    }

    #[test]
    fn an_end_line_with_another_label_drops_the_block() {
        let text =
            b"-----BEGIN A-----\nQUJD\n-----END B-----\n-----BEGIN C-----\nQUJD\n-----END C-----\n";
        let labels: Vec<_> = blocks(text).iter().map(PemBlock::label).collect();
        assert_eq!(labels, ["C"]);
    }

    #[test]
    fn a_block_without_an_end_line_is_not_returned() {
        assert!(blocks(b"-----BEGIN A-----\nQUJD\n").is_empty());
    }

    #[test]
    fn a_repeated_begin_line_starts_the_block_again() {
        let text = b"-----BEGIN A-----\n-----BEGIN A-----\nQUJD\n-----END A-----\n";
        let found = blocks(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line(), 2);
        assert_eq!(found[0].decode().unwrap().as_slice(), b"ABC");
    }

    #[test]
    fn a_begin_line_must_start_at_the_line_start() {
        assert!(blocks(b" -----BEGIN A-----\nQUJD\n-----END A-----\n").is_empty());
    }

    #[test]
    fn headers_are_read_and_not_decoded() {
        let text = b"-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,00\n\nQUJD\n-----END RSA PRIVATE KEY-----\n";
        let block = blocks(text)[0];
        assert!(block.has_headers());
        assert!(block.is_encrypted());
        assert_eq!(block.decode().unwrap().as_slice(), b"ABC");
    }

    #[test]
    fn a_block_without_headers_is_not_encrypted() {
        let block = blocks(b"-----BEGIN A-----\nQUJD\n-----END A-----\n")[0];
        assert!(!block.has_headers());
        assert!(!block.is_encrypted());
    }

    #[test]
    fn an_empty_body_decodes_to_no_bytes() {
        let block = blocks(b"-----BEGIN A-----\n-----END A-----\n")[0];
        assert!(block.decode().unwrap().is_empty());
    }

    #[test]
    fn a_bad_body_gives_a_base64_error() {
        let block = blocks(b"-----BEGIN A-----\nQU*D\n-----END A-----\n")[0];
        assert_eq!(block.decode(), Err(Base64Error::Character { offset: 2 }));
    }

    #[test]
    fn debug_shows_no_body() {
        let block = blocks(b"-----BEGIN A-----\nc2VjcmV0\n-----END A-----\n")[0];
        let text = format!("{block:?}");
        assert!(!text.contains("c2VjcmV0"));
        assert!(text.contains("body_len: 9"));
    }

    #[test]
    fn the_marker_is_found_anywhere() {
        assert!(has_pem_marker(b"text -----BEGIN"));
        assert!(!has_pem_marker(b"-----BEGI"));
        assert!(!has_pem_marker(b"\x30\x82"));
    }
}
