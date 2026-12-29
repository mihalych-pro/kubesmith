//! Named placeholders in localized text.

use std::collections::BTreeSet;

/// Return the placeholder names of `template`.
pub(crate) fn placeholders(template: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = template;
    while let Some(((_, name), after)) = next_placeholder(rest) {
        found.insert(name.to_owned());
        rest = after;
    }
    found
}

/// Replace each `{name}` with its argument. Names match `[a-z0-9-]+`.
/// Leave missing arguments in braces and insert argument values as literal text.
pub fn interpolate(template: &str, args: &[(&str, impl AsRef<str>)]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(((before, name), after)) = next_placeholder(rest) {
        output.push_str(before);
        match args.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => output.push_str(value.as_ref()),
            None => {
                output.push('{');
                output.push_str(name);
                output.push('}');
            }
        }
        rest = after;
    }
    output.push_str(rest);
    output
}

/// Find the next placeholder `{name}` in `text`. Return the text before it, its name and the
/// text after it. A name has lowercase ASCII letters, digits and `-`.
fn next_placeholder(text: &str) -> Option<((&str, &str), &str)> {
    let mut offset = 0;
    while let Some(open) = text[offset..].find('{').map(|found| found + offset) {
        let candidate = &text[open + 1..];
        let length = candidate
            .bytes()
            .take_while(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
            .count();
        if length > 0 && candidate.as_bytes().get(length) == Some(&b'}') {
            let name = &candidate[..length];
            return Some(((&text[..open], name), &candidate[length + 1..]));
        }
        offset = open + 1;
    }
    None
}

/// Write placeholder names as `{a}, {b}`, or `none`.
pub(crate) fn display_names(set: &BTreeSet<String>) -> String {
    if set.is_empty() {
        return "none".to_owned();
    }
    set.iter()
        .map(|name| format!("{{{name}}}"))
        .collect::<Vec<_>>()
        .join(", ")
}
