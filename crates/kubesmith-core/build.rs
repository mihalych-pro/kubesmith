//! Build script of kubesmith-core. It checks `KUBESMITH_VERSION` and gives it to the code.

use std::env::{self, VarError};

#[path = "src/version_check.rs"]
mod version_check;

fn main() {
    let value = match env::var(version_check::VARIABLE) {
        Ok(value) => Some(value),
        Err(VarError::NotPresent) => None,
        Err(VarError::NotUnicode(value)) => panic!(
            "{}={} is not a SemVer version: the value is not UTF-8",
            version_check::VARIABLE,
            value.to_string_lossy()
        ),
    };
    let version = version_check::build_version(value.as_deref()).unwrap_or_else(|message| {
        panic!("{message}");
    });
    println!("cargo::rustc-env={}={version}", version_check::VARIABLE);
    println!("cargo::rerun-if-env-changed={}", version_check::VARIABLE);
}
