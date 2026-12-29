//! Core of kubesmith: the version line, the lossless YAML document layer, the kubeconfig schema,
//! the field help, the kubeconfig model, the local inspectors, validation and the user-facing
//! texts.

pub mod cli;
pub mod cluster_editor;
pub mod context_editor;
pub mod discovery;
pub mod exec_presets;
pub mod files;
pub mod host;
pub mod i18n;
pub mod inspect;
pub mod model;
pub mod schema;
pub mod settings;
pub mod theme;
pub mod user_editor;
pub mod validation;
pub mod yaml;

#[cfg(test)]
mod version_check;

/// Version of this build. The build script takes it from `KUBESMITH_VERSION`, or uses `0.0.0-dev`.
pub const VERSION: &str = env!("KUBESMITH_VERSION");

/// Product name printed in the version line.
const PRODUCT_NAME: &str = "kubesmith";

/// Return the version line for `name` and `version`, for example `kubesmith 1.2.3`.
fn format_version_line(name: &str, version: &str) -> String {
    format!("{name} {version}")
}

/// Return the version line of this build. It uses `VERSION`.
pub fn version_line() -> String {
    format_version_line(PRODUCT_NAME, VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_joins_name_and_version_with_one_space() {
        assert_eq!(format_version_line("kubesmith", "1.2.3"), "kubesmith 1.2.3");
    }
}
