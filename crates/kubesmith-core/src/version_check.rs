//! Check of the build version. `build.rs` uses this file, and the library compiles it for its unit tests only.

/// Name of the environment variable that gives the version of the build.
pub const VARIABLE: &str = "KUBESMITH_VERSION";

/// Version of a build when `KUBESMITH_VERSION` is not set.
pub const DEFAULT: &str = "0.0.0-dev";

/// Return the build version for the value of `KUBESMITH_VERSION`.
/// `None` gives `DEFAULT`. A value that is not a SemVer version gives an error message
/// that names the variable and the value.
pub fn build_version(value: Option<&str>) -> Result<&str, String> {
    let version = value.unwrap_or(DEFAULT);
    match semver::Version::parse(version) {
        Ok(_) => Ok(version),
        Err(error) => Err(format!(
            "{VARIABLE}={version} is not a SemVer version: {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_value_gives_the_default_version() {
        assert_eq!(build_version(None), Ok("0.0.0-dev"));
    }

    #[test]
    fn release_and_pre_release_values_pass_unchanged() {
        for value in ["1.2.0", "1.2.0-rc.1", "0.0.0-dev-ab28d82"] {
            assert_eq!(build_version(Some(value)), Ok(value));
        }
    }

    #[test]
    fn dev_value_with_a_hash_of_digits_passes() {
        assert_eq!(
            build_version(Some("0.0.0-dev-0123456")),
            Ok("0.0.0-dev-0123456")
        );
    }

    #[test]
    fn invalid_values_give_a_message_with_the_variable_and_the_value() {
        for value in ["v1.2.0", "1.2", "", "0.0.0-dev.0123456"] {
            let message = build_version(Some(value)).expect_err(value);
            let prefix = format!("KUBESMITH_VERSION={value} is not a SemVer version: ");
            assert!(message.starts_with(&prefix), "message: {message}");
        }
    }
}
