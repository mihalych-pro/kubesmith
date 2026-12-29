//! The rule for host names, for example the names of `--allowed-host`.

/// Return true when `value` is a host name without port or scheme (RFC 1123).
/// The name has one or more labels between dots. Each label has one or more ASCII letters,
/// digits or `-`, and does not start or end with `-`.
pub fn is_host_name(value: &str) -> bool {
    value.split('.').all(is_label)
}

/// Return true when `label` is one valid label of a host name.
fn is_label(label: &str) -> bool {
    !label.is_empty()
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_letters_digits_dots_and_inner_hyphens_are_host_names() {
        for value in [
            "kube",
            "kube.lan",
            "Proxy-1.Example.LAN",
            "host-2",
            "10.0.0.5",
            "a--b.lan",
        ] {
            assert!(is_host_name(value), "value {value}");
        }
    }

    #[test]
    fn other_values_are_not_host_names() {
        for value in [
            "",
            "http://kube.lan",
            "kube.lan:8820",
            "kube.lan/",
            "[::1]",
            "kube_lan",
            "kube..lan",
            ".kube.lan",
            "kube.lan.",
            "*.kube.lan",
            "kube lan",
            "-port",
            "kube-",
            "kube.-lan",
            "kube.lan-",
        ] {
            assert!(!is_host_name(value), "value {value}");
        }
    }
}
