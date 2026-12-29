//! Flag name patterns and the secret parts of exec arguments.

use std::fmt;
use std::sync::LazyLock;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use super::SecretPart;

/// The built-in patterns of secret flag names. The match ignores case.
pub const DEFAULT_ARG_PATTERNS: [&str; 5] =
    ["*secret*", "*token*", "*pass*", "*key*", "*credential*"];

/// The compiled built-in patterns. The first use compiles them once.
static DEFAULT_PATTERNS: LazyLock<SecretPatterns> = LazyLock::new(|| {
    // The built-in patterns are valid globs. The tests of the default
    // patterns fail when one of them is not.
    SecretPatterns::new(&DEFAULT_ARG_PATTERNS).unwrap_or_else(|_| SecretPatterns {
        patterns: Vec::new(),
        set: GlobSet::empty(),
    })
});

/// A checked list of glob patterns that mark a flag name as secret.
///
/// A pattern is matched against the whole flag name, without the leading
/// dashes and without the `=` part. The match ignores case.
#[derive(Clone)]
pub struct SecretPatterns {
    patterns: Vec<String>,
    set: GlobSet,
}

impl SecretPatterns {
    /// Build the matcher from `patterns`. The list replaces the built-in
    /// list. An empty list marks no flag.
    ///
    /// # Errors
    ///
    /// Returns [`PatternError::InvalidGlob`] with the first pattern that is
    /// not a valid glob, or [`PatternError::TooComplex`] when the patterns
    /// together are too large to compile.
    pub fn new<S: AsRef<str>>(patterns: &[S]) -> Result<Self, PatternError> {
        let mut builder = GlobSetBuilder::new();
        for pattern in patterns {
            let pattern = pattern.as_ref();
            let glob = GlobBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .map_err(|_| PatternError::InvalidGlob {
                    pattern: pattern.to_owned(),
                })?;
            builder.add(glob);
        }
        let set = builder.build().map_err(|_| PatternError::TooComplex)?;
        let patterns = patterns
            .iter()
            .map(|pattern| pattern.as_ref().to_owned())
            .collect();
        Ok(Self { patterns, set })
    }

    /// Return the patterns in the order of the list.
    pub fn patterns(&self) -> &[String] {
        &self.patterns
    }

    /// Return true when the flag name `name` matches a pattern.
    pub fn is_secret_flag(&self, name: &str) -> bool {
        self.set.is_match(name)
    }

    /// Return the compiled built-in patterns.
    pub(crate) fn built_in() -> &'static Self {
        &DEFAULT_PATTERNS
    }
}

impl Default for SecretPatterns {
    /// Return the matcher of [`DEFAULT_ARG_PATTERNS`].
    fn default() -> Self {
        Self::built_in().clone()
    }
}

impl fmt::Debug for SecretPatterns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SecretPatterns")
            .field(&self.patterns)
            .finish()
    }
}

/// An error in a list of secret argument patterns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternError {
    /// `pattern` is not a valid glob.
    InvalidGlob {
        /// The pattern as the caller gave it.
        pattern: String,
    },
    /// The patterns together are too large to compile.
    TooComplex,
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGlob { pattern } => {
                write!(f, "secret argument pattern {pattern:?} is not a valid glob")
            }
            Self::TooComplex => {
                f.write_str("the secret argument patterns are too large to compile")
            }
        }
    }
}

impl std::error::Error for PatternError {}

/// The secret part of one exec argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgSecret {
    /// The position of the argument in the list, starting at 0.
    pub index: usize,
    /// The secret part of the argument.
    pub part: SecretPart,
}

/// Return the secret parts of `args`, in the order of the list.
///
/// An argument that starts with `-` is a flag. Its name is the text after
/// the leading dashes and before the first `=`. When the name matches
/// `patterns`, the text after `=` is secret. A matching flag without `=`
/// makes the next argument secret, unless that argument starts with `-`.
/// An empty secret part is not listed.
pub fn secret_args<S: AsRef<str>>(args: &[S], patterns: &SecretPatterns) -> Vec<ArgSecret> {
    secret_parts(args.iter().map(|arg| Some(arg.as_ref())), patterns)
}

/// Return the secret parts of `args` as [`secret_args`] does. `None` is an
/// argument that is not a scalar: it is no flag, and it is secret when it
/// follows a matching flag without `=`.
pub(crate) fn secret_parts<'a>(
    args: impl IntoIterator<Item = Option<&'a str>>,
    patterns: &SecretPatterns,
) -> Vec<ArgSecret> {
    let mut secrets = Vec::new();
    let mut value_follows = false;
    for (index, arg) in args.into_iter().enumerate() {
        let is_flag = arg.is_some_and(|text| text.starts_with('-'));
        if std::mem::take(&mut value_follows) && !is_flag {
            if arg != Some("") {
                secrets.push(ArgSecret {
                    index,
                    part: SecretPart::Whole,
                });
            }
            continue;
        }
        let Some(arg) = arg.filter(|_| is_flag) else {
            continue;
        };
        let flag = arg.trim_start_matches('-');
        let (name, value) = match flag.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (flag, None),
        };
        if name.is_empty() || !patterns.is_secret_flag(name) {
            continue;
        }
        match value {
            Some("") => {}
            Some(value) => secrets.push(ArgSecret {
                index,
                part: SecretPart::Range(arg.len() - value.len()..arg.len()),
            }),
            None => value_follows = true,
        }
    }
    secrets
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Return the secret texts of `args`.
    fn secret_texts<'a>(args: &[&'a str], patterns: &SecretPatterns) -> Vec<&'a str> {
        secret_args(args, patterns)
            .into_iter()
            .map(|secret| match secret.part {
                SecretPart::Whole => args[secret.index],
                SecretPart::Range(range) => &args[secret.index][range],
            })
            .collect()
    }

    #[test]
    fn default_patterns_find_values_after_equals_and_in_the_next_argument() {
        let args = [
            "oidc-login",
            "get-token",
            "--oidc-client-secret=abc",
            "--token",
            "xyz",
            "--cluster-name",
            "dev",
        ];
        let secrets = secret_args(&args, &SecretPatterns::default());
        assert_eq!(
            secrets,
            [
                ArgSecret {
                    index: 2,
                    part: SecretPart::Range(21..24),
                },
                ArgSecret {
                    index: 4,
                    part: SecretPart::Whole,
                },
            ]
        );
    }

    #[test]
    fn default_patterns_find_password_and_leave_other_flags() {
        let args = ["--password=x", "--cluster-name", "x", "get-token"];
        assert_eq!(secret_texts(&args, &SecretPatterns::default()), ["x"]);
        assert_eq!(secret_args(&args, &SecretPatterns::default())[0].index, 0);
        assert_eq!(SecretPatterns::default().patterns(), DEFAULT_ARG_PATTERNS);
    }

    #[test]
    fn default_patterns_ignore_case_and_single_dashes() {
        let args = ["-Client-SECRET", "s1", "---API-Key=s2", "-p", "s3"];
        assert_eq!(
            secret_texts(&args, &SecretPatterns::default()),
            ["s1", "s2"]
        );
    }

    #[test]
    fn next_argument_that_is_a_flag_is_not_secret() {
        let args = ["--use-token", "--verbose"];
        assert!(secret_args(&args, &SecretPatterns::default()).is_empty());
    }

    #[test]
    fn flag_after_a_secret_flag_is_checked_itself() {
        let args = ["--token", "--client-secret", "abc"];
        assert_eq!(secret_texts(&args, &SecretPatterns::default()), ["abc"]);
    }

    #[test]
    fn secret_flag_at_the_end_or_with_empty_value_lists_nothing() {
        let patterns = SecretPatterns::default();
        assert!(secret_args(&["--token"], &patterns).is_empty());
        assert!(secret_args(&["--token="], &patterns).is_empty());
        assert!(secret_args(&["--token", ""], &patterns).is_empty());
    }

    #[test]
    fn only_the_first_equals_ends_the_flag_name() {
        let args = ["--token=a=b"];
        assert_eq!(secret_texts(&args, &SecretPatterns::default()), ["a=b"]);
    }

    #[test]
    fn dashes_alone_are_no_flag() {
        let patterns = SecretPatterns::new(&["*"]).expect("valid pattern");
        assert!(secret_args(&["--", "value", "-"], &patterns).is_empty());
    }

    #[test]
    fn real_plugin_command_lines_mask_only_secret_values() {
        let patterns = SecretPatterns::default();
        // Azure kubelogin, service principal login with a secret.
        let azure = [
            "get-token",
            "--environment",
            "AzurePublicCloud",
            "--server-id",
            "fictional-server-id",
            "--client-id",
            "fictional-client-id",
            "--client-secret",
            "fictional-secret",
            "--tenant-id",
            "fictional-tenant",
            "--login",
            "spn",
        ];
        assert_eq!(secret_texts(&azure, &patterns), ["fictional-secret"]);
        // int128 kubelogin with the password grant.
        let oidc = [
            "oidc-login",
            "get-token",
            "--oidc-issuer-url=https://issuer.example.invalid",
            "--oidc-client-id=fictional-client",
            "--oidc-client-secret=fictional-secret",
            "--grant-type=password",
            "--username=fictional-user",
            "--password=fictional-password",
        ];
        assert_eq!(
            secret_texts(&oidc, &patterns),
            ["fictional-secret", "fictional-password"]
        );
        // AWS CLI.
        let aws = [
            "eks",
            "get-token",
            "--cluster-name",
            "fictional-cluster",
            "--region",
            "eu-west-1",
            "--role-arn",
            "arn:aws:iam::000000000000:role/fictional",
        ];
        assert!(secret_args(&aws, &patterns).is_empty());
    }

    #[test]
    fn custom_patterns_replace_the_defaults() {
        let patterns = SecretPatterns::new(&["*region*"]).expect("valid pattern");
        let args = ["--region", "eu-1", "--token=abc"];
        assert_eq!(secret_texts(&args, &patterns), ["eu-1"]);
        assert_eq!(patterns.patterns(), ["*region*"]);
    }

    #[test]
    fn default_patterns_find_credential_flags() {
        let args = ["--client-credential=x", "--Credential", "y"];
        assert_eq!(secret_texts(&args, &SecretPatterns::default()), ["x", "y"]);
    }

    #[test]
    fn custom_pattern_without_wildcards_matches_the_whole_name() {
        let patterns = SecretPatterns::new(&["token"]).expect("valid pattern");
        let args = [
            "-token",
            "a",
            "--token",
            "b",
            "--TOKEN=c",
            "--token-cache",
            "d",
        ];
        assert_eq!(secret_texts(&args, &patterns), ["a", "b", "c"]);
    }

    #[test]
    fn empty_pattern_list_marks_nothing() {
        let patterns = SecretPatterns::new::<&str>(&[]).expect("empty list is valid");
        assert!(secret_args(&["--token=abc"], &patterns).is_empty());
    }

    #[test]
    fn invalid_pattern_names_the_pattern() {
        let error = SecretPatterns::new(&["*token*", "[abc"]).unwrap_err();
        assert_eq!(
            error,
            PatternError::InvalidGlob {
                pattern: "[abc".to_owned()
            }
        );
        assert!(error.to_string().contains("[abc"), "{error}");
    }

    #[test]
    fn debug_shows_the_patterns() {
        let patterns = SecretPatterns::new(&["*region*"]).expect("valid pattern");
        assert_eq!(format!("{patterns:?}"), r#"SecretPatterns(["*region*"])"#);
    }
}
