//! Unit tests of `validate` with fictional in-memory documents.

mod cluster;
mod data;
mod document;
mod fixtures;
mod references;
mod secrets;
mod urls_and_files;
mod user;

use super::{Code, Diagnostic, Options, validate};
use crate::inspect::time::UnixTime;
use crate::model::Kubeconfig;
use crate::yaml::YamlPath;

/// The time of the tests: 2027-01-01T00:00:00Z.
pub(super) const NOW: UnixTime = UnixTime(1_798_761_600);

/// A valid configuration: one cluster, one user with a token and one context that names both.
pub(super) const VALID: &str = "\
apiVersion: v1
kind: Config
clusters:
- name: dev
  cluster:
    server: https://dev.example.invalid
users:
- name: dev
  user:
    token: fictional-opaque-token
contexts:
- name: dev
  context:
    cluster: dev
    user: dev
current-context: dev
";

/// Parse a path like `clusters[0].cluster.server`. A key holds no `.` or `[`.
pub(super) fn path(text: &str) -> YamlPath {
    let mut path = YamlPath::root();
    for part in text.split('.').filter(|part| !part.is_empty()) {
        let (key, indexes) = part.split_once('[').unwrap_or((part, ""));
        if !key.is_empty() {
            path = path.key(key);
        }
        for index in indexes.split('[') {
            if let Some(number) = index.strip_suffix(']') {
                path = path.index(number.parse().unwrap());
            }
        }
    }
    path
}

/// Validate `text` at `NOW` with file checks off.
pub(super) fn run(text: &str) -> Vec<Diagnostic> {
    run_with(text, &Options::new(NOW))
}

/// Validate `text` with `options`.
pub(super) fn run_with(text: &str, options: &Options) -> Vec<Diagnostic> {
    validate(&Kubeconfig::parse(text).unwrap(), options)
}

/// Return the codes of `diagnostics` in order.
pub(super) fn codes(diagnostics: &[Diagnostic]) -> Vec<Code> {
    diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect()
}

/// Return the only diagnostic with `code`. Fail when there is none or more than one.
pub(super) fn only(diagnostics: &[Diagnostic], code: Code) -> Diagnostic {
    let found: Vec<&Diagnostic> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == code)
        .collect();
    assert_eq!(found.len(), 1, "{code}: {diagnostics:#?}");
    found[0].clone()
}

/// Return true when `diagnostics` has a diagnostic with `code`.
pub(super) fn has(diagnostics: &[Diagnostic], code: Code) -> bool {
    diagnostics.iter().any(|diagnostic| diagnostic.code == code)
}

/// Return `VALID` with `from` replaced by `to`. Fail when `from` is not in it.
pub(super) fn valid_with(from: &str, to: &str) -> String {
    assert!(VALID.contains(from), "{from}");
    VALID.replacen(from, to, 1)
}

#[test]
fn the_valid_configuration_gives_no_diagnostic() {
    assert_eq!(run(VALID), []);
}

#[test]
fn the_same_model_gives_the_same_list() {
    let text = "kind: Pod\nusers:\n- name: a\n- name: a\ncontexts:\n- context: {cluster: x}\ncurrent-context: y\n";
    assert_eq!(run(text), run(text));
}
