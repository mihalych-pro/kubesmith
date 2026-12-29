use std::collections::HashSet;
use std::path::Path;

// Leave space for the backup stamp and its largest sequence number.
pub(super) const MAX_WRITE_NAME: usize = 255 - ".bak-00000000-000000-100".len();
pub(super) const TEMP_PREFIX: &str = ".kubesmith-write-";

pub(super) fn valid(name: &str) -> bool {
    if name.is_empty()
        || name.trim() != name
        || name.ends_with('.')
        || name.len() > 255
        || name.chars().any(|c| {
            c.is_control()
                || matches!(c,
            '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\u{061c}' |
            '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or_default().trim_end();
    !lower.starts_with(TEMP_PREFIX)
        && !(lower.starts_with('.') && lower.ends_with(".tmp"))
        && !lower.ends_with(".lock")
        && !matches!(stem, "con" | "aux" | "nul" | "prn" | "conin$" | "conout$")
        && !stem
            .strip_prefix("com")
            .or_else(|| stem.strip_prefix("lpt"))
            .is_some_and(|number| {
                matches!(
                    number,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
}

pub(super) fn folder_label(path: &Path, used: &mut HashSet<String>) -> String {
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| valid(s))
        .unwrap_or("…");
    let mut label = base.to_owned();
    let mut n = 2;
    while !used.insert(label.clone()) {
        label = format!("{base} ({n})");
        n += 1;
    }
    label
}

#[cfg(target_os = "macos")]
pub(super) fn binding_name(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    name.to_lowercase().nfd().collect()
}

#[cfg(windows)]
pub(super) fn binding_name(name: &str) -> String {
    name.to_uppercase()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn binding_name(name: &str) -> String {
    name.to_owned()
}

// The directory backend needs a local drive path for enumeration and rename.
#[cfg(windows)]
pub(super) fn local_drive(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        && path.components().all(|component| match component {
            Component::Normal(name) => name.to_str().is_some_and(|s| !s.ends_with(['.', ' '])),
            _ => true,
        })
}

pub(super) fn numbered(name: &str, index: usize) -> String {
    let suffix = format!(" ({index})");
    let room = MAX_WRITE_NAME - suffix.len();
    let split = name
        .rfind('.')
        .filter(|&i| i > 0 && name.len() - i < room)
        .unwrap_or(name.len());
    let (stem, extension) = name.split_at(split);
    let stem = &stem[..stem.floor_char_boundary(room - extension.len())];
    format!("{stem}{suffix}{extension}")
}
