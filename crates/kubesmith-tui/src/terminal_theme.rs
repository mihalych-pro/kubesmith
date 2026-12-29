//! Best-effort terminal background and foreground discovery.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TerminalColors {
    pub foreground: (u8, u8, u8),
    pub background: (u8, u8, u8),
}

/// Parse OSC 10/11 replies without exposing terminal bytes in diagnostics.
pub(crate) fn parse_replies(bytes: &[u8]) -> Option<TerminalColors> {
    let text = String::from_utf8_lossy(bytes);
    let mut foreground = None;
    let mut background = None;
    for (code, value) in [("10", &mut foreground), ("11", &mut background)] {
        let marker = format!("\u{1b}]{code};rgb:");
        let Some(start) = text.find(&marker) else {
            continue;
        };
        let tail = &text[start + marker.len()..];
        let end = tail.find(['\u{7}', '\u{1b}']).unwrap_or(tail.len());
        let channels: Vec<_> = tail[..end].split('/').collect();
        if channels.len() != 3 || channels.iter().any(|channel| channel.len() < 2) {
            continue;
        }
        let Ok(red) = u16::from_str_radix(channels[0], 16) else {
            continue;
        };
        let Ok(green) = u16::from_str_radix(channels[1], 16) else {
            continue;
        };
        let Ok(blue) = u16::from_str_radix(channels[2], 16) else {
            continue;
        };
        *value = Some(((red >> 8) as u8, (green >> 8) as u8, (blue >> 8) as u8));
    }
    Some(TerminalColors {
        foreground: foreground?,
        background: background?,
    })
}

/// Query OSC 10 and 11 with a short bounded wait. Any failure means no query result.
#[cfg(unix)]
pub(crate) fn query() -> Option<TerminalColors> {
    if std::env::var_os("TERM").is_some_and(|term| term == "dumb") {
        return None;
    }
    let mut output = io::stdout();
    output.write_all(b"\x1b]10;?\x07\x1b]11;?\x07").ok()?;
    output.flush().ok()?;

    let deadline = Instant::now() + Duration::from_millis(80);
    let mut bytes = Vec::with_capacity(256);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || bytes.len() >= 1024 {
            break;
        }
        let milliseconds = remaining.as_millis().min(i32::MAX as u128) as i64;
        let mut input = io::stdin();
        let mut poll = [rustix::event::PollFd::new(
            &input,
            rustix::event::PollFlags::IN,
        )];
        let timeout = rustix::event::Timespec {
            tv_sec: milliseconds / 1000,
            tv_nsec: (milliseconds % 1000) * 1_000_000,
        };
        if rustix::event::poll(&mut poll, Some(&timeout)).ok()? == 0 {
            break;
        }
        let mut chunk = [0_u8; 256];
        let count = input.read(&mut chunk).ok()?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(colors) = parse_replies(&bytes) {
            return Some(colors);
        }
    }
    parse_replies(&bytes)
}

#[cfg(not(unix))]
pub(crate) fn query() -> Option<TerminalColors> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bel_and_st_osc_replies() {
        let bytes = b"\x1b]10;rgb:ffff/0000/8000\x07\x1b]11;rgb:1010/2020/3030\x1b\\";
        assert_eq!(
            parse_replies(bytes),
            Some(TerminalColors {
                foreground: (255, 0, 128),
                background: (16, 32, 48)
            })
        );
    }

    #[test]
    fn refuses_incomplete_replies() {
        assert_eq!(parse_replies(b"\x1b]10;rgb:ffff/0000/0000\x07"), None);
    }
}
