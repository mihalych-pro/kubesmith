//! The command line of `kubesmith` and `kubesmith-gui`.
//!
//! One definition serves both applications and the generators of the shell
//! completions and the man pages. The functions of [`CommonArgs`] turn the
//! flags into settings overrides, kubeconfig sources and scan options. They
//! read no environment variable: the caller passes the values.
//!
//! ```
//! use clap::Parser;
//! use kubesmith_core::cli::{CliPath, CliPaths, KubesmithArgs};
//!
//! let args = KubesmithArgs::try_parse_from(["kubesmith", "-d", "team", "--lang", "de"]).unwrap();
//! assert!(!args.web);
//! assert_eq!(args.common.paths, CliPaths(vec![CliPath::Folder("team".into())]));
//! ```

mod paths;
mod startup;

pub use paths::{CliPath, CliPaths};

/// The network MCP listener requested by the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpListen {
    /// Use the default address, or inherit the web bind IP when both are enabled.
    Default,
    /// Listen on this address.
    Exact(SocketAddr),
}

#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::net::SocketAddr;
use std::path::PathBuf;

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Args, Command, CommandFactory, FromArgMatches, Parser};

use crate::discovery::NamePatterns;
use crate::i18n;
use crate::schema::Language;
use crate::settings::ThemeMode;

/// The flags that `kubesmith` and `kubesmith-gui` share.
#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
pub struct CommonArgs {
    /// File, folder and positional inputs in argument order.
    #[command(flatten)]
    pub paths: CliPaths,

    /// Scan folders with no depth limit. --max-depth sets a limit.
    #[arg(long)]
    pub recursive: bool,

    /// Scan folders down to depth N. Depth 1 is the files in the folder.
    #[arg(long, value_name = "N", value_parser = parse_max_depth)]
    pub max_depth: Option<usize>,

    /// Skip the files and folders whose name matches GLOB in folder scans. Repeat the flag for
    /// more patterns. The patterns add to the files.ignore list of the settings.
    #[arg(long = "ignore", value_name = "GLOB", value_parser = parse_ignore)]
    pub ignore: Vec<String>,

    /// Do not write kubeconfig files in this run.
    #[arg(long)]
    pub read_only: bool,

    /// The language of the interface for this run.
    #[arg(long, value_name = "LANG", value_parser = language_parser(), ignore_case = true)]
    pub lang: Option<Language>,

    /// The color mode of the interface for this run.
    #[arg(long, value_name = "MODE", value_parser = theme_parser(), ignore_case = true)]
    pub theme: Option<ThemeMode>,

    /// Use this settings file. The environment variable KUBESMITH_CONFIG names a file too; the
    /// flag wins.
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,
}

/// The command line of `kubesmith`: the terminal interface and optional web or MCP services.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(
    name = "kubesmith",
    bin_name = "kubesmith",
    version = crate::VERSION,
    about = "Edit kubeconfig files in the terminal, or serve web and MCP interfaces."
)]
pub struct KubesmithArgs {
    /// The common flags.
    #[command(flatten)]
    pub common: CommonArgs,

    /// Serve the interface to a browser. Share kubeconfigs from ~/.kube, sources.folders,
    /// --dir and positional folders with all clients. Ignore positional files and KUBECONFIG.
    /// Conflicts with --file.
    #[arg(long, conflicts_with = "files", help_heading = "Web mode")]
    pub web: bool,

    /// Listen on this IP address and port, for example 0.0.0.0:8820.
    #[arg(
        long,
        value_name = "ADDR:PORT",
        value_parser = parse_listen,
        requires = "web",
        help_heading = "Web mode"
    )]
    pub listen: Option<SocketAddr>,

    /// Protect web and network MCP listeners with this password. The environment and settings
    /// provide alternatives when the flag is absent.
    #[arg(
        long = "web-password",
        value_name = "PASSWORD",
        help_heading = "Web mode"
    )]
    pub web_password: Option<String>,

    /// Run the MCP server over standard input and standard output.
    #[arg(long, help_heading = "MCP")]
    pub mcp: bool,

    /// Run the MCP server over Streamable HTTP. With no value, use the default address.
    #[arg(
        long = "mcp-listen",
        value_name = "ADDR:PORT",
        num_args = 0..=1,
        default_missing_value = "",
        value_parser = parse_optional_listen,
        help_heading = "MCP"
    )]
    pub mcp_listen: Option<McpListen>,

    /// Also accept requests for this host name. Repeat the flag for more names.
    #[arg(
        long = "allowed-host",
        value_name = "NAME",
        value_parser = parse_host_name,
        requires = "web",
        help_heading = "Web mode"
    )]
    pub allowed_hosts: Vec<String>,
}

/// The command line of `kubesmith-gui`.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(
    name = "kubesmith-gui",
    bin_name = "kubesmith-gui",
    version = crate::VERSION,
    about = "Edit kubeconfig files in the kubesmith desktop application."
)]
pub struct GuiArgs {
    /// The common flags.
    #[command(flatten)]
    pub common: CommonArgs,
}

impl KubesmithArgs {
    /// Validate relationships that depend on more than one service mode.
    pub fn validate_modes(&self) -> Result<(), &'static str> {
        if self.web_password.is_some() && !self.web && self.mcp_listen.is_none() {
            Err("--web-password requires --web or --mcp-listen")
        } else {
            Ok(())
        }
    }

    /// Parse the arguments of this process.
    ///
    /// # Errors
    ///
    /// Returns the [`clap::Error`] of a usage error, or of `--help` and
    /// `--version`. [`clap::Error::print`] writes it and
    /// [`clap::Error::exit_code`] gives its exit code.
    pub fn try_parse_process() -> Result<Self, clap::Error> {
        let args: Vec<OsString> = std::env::args_os().collect();
        let language = language_from_args(&args);
        Self::try_parse_from_language(args, language)
    }

    /// Parse arguments with localized command descriptions.
    pub fn try_parse_from_language<I, T>(args: I, language: Language) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let matches = kubesmith_command(language).try_get_matches_from(args)?;
        Self::from_arg_matches(&matches)
    }

    /// Return the localized mode validation error.
    pub fn validate_modes_for(&self, language: Language) -> Result<(), String> {
        self.validate_modes()
            .map_err(|_| cli_text(language, "web-password-requires"))
    }
}

impl GuiArgs {
    /// Parse the arguments of this process.
    ///
    /// # Errors
    ///
    /// Returns the [`clap::Error`] of a usage error, or of `--help` and
    /// `--version`. [`clap::Error::print`] writes it and
    /// [`clap::Error::exit_code`] gives its exit code.
    pub fn try_parse_process() -> Result<Self, clap::Error> {
        let args: Vec<OsString> = std::env::args_os().collect();
        let language = language_from_args(&args);
        Self::try_parse_from_language(args, language)
    }

    /// Parse arguments with localized command descriptions.
    pub fn try_parse_from_language<I, T>(args: I, language: Language) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let matches = gui_command(language).try_get_matches_from(args)?;
        Self::from_arg_matches(&matches)
    }
}

/// Return the localized `kubesmith` command definition.
pub fn kubesmith_command(language: Language) -> Command {
    localize_command(KubesmithArgs::command(), language, false)
}

/// Return the localized `kubesmith-gui` command definition.
pub fn gui_command(language: Language) -> Command {
    localize_command(GuiArgs::command(), language, true)
}

/// Return the explicit language in raw arguments, or English when it is absent or invalid.
pub fn language_from_args<I, T>(args: I) -> Language
where
    I: IntoIterator<Item = T>,
    T: AsRef<OsStr>,
{
    let mut values = args.into_iter().skip(1);
    while let Some(value) = values.next() {
        let value = value.as_ref();
        if value == OsStr::new("--") {
            break;
        }
        if value == OsStr::new("--lang") {
            if let Some(value) = values.next()
                && let Some(language) = value.as_ref().to_str().and_then(|code| code.parse().ok())
            {
                return language;
            }
            continue;
        }
        if let Some(value) = value
            .to_str()
            .and_then(|value| value.strip_prefix("--lang="))
            && let Ok(language) = value.parse()
        {
            return language;
        }
    }
    Language::En
}

fn cli_text(language: Language, key: &str) -> String {
    i18n::text("cli", key, language)
        .and_then(|entry| entry.field("message"))
        .unwrap_or(key)
        .to_owned()
}

fn localize_command(mut command: Command, language: Language, gui: bool) -> Command {
    command.build();
    let about = cli_text(language, if gui { "about-gui" } else { "about-kubesmith" });
    let usage = cli_text(language, "usage-heading");
    command = command.about(about).help_template(format!(
        "{{bin}} {{version}}\n\n{{about}}\n\n{usage} {{usage}}\n\n{{all-args}}\n"
    ));
    command.mut_args(|arg| {
        let key = match arg.get_id().as_str() {
            "files" => Some("files"),
            "dirs" => Some("dirs"),
            "paths" => Some("paths"),
            "recursive" => Some("recursive"),
            "max_depth" => Some("max-depth"),
            "ignore" => Some("ignore"),
            "read_only" => Some("read-only"),
            "lang" => Some("lang"),
            "theme" => Some("theme"),
            "config" => Some("config"),
            "web" if !gui => Some("web"),
            "listen" if !gui => Some("listen"),
            "web_password" if !gui => Some("web-password"),
            "allowed_hosts" if !gui => Some("allowed-host"),
            "mcp" if !gui => Some("mcp"),
            "mcp_listen" if !gui => Some("mcp-listen"),
            "help" => Some("help"),
            "version" => Some("version"),
            _ => None,
        };
        let arg = match arg.get_id().as_str() {
            "max_depth" => {
                arg.value_parser(move |value: &str| parse_max_depth_for(language, value))
            }
            "ignore" => arg.value_parser(move |value: &str| parse_ignore_for(language, value)),
            _ => arg,
        };
        match key {
            Some(key) => arg.help(cli_text(language, key)),
            None => arg,
        }
    })
}

/// Read the value of `--listen`: an IP address and a port, for example `0.0.0.0:8820`.
fn parse_listen(value: &str) -> Result<SocketAddr, String> {
    value
        .parse::<SocketAddr>()
        .map_err(|_| format!("'{value}' is not an address of the form IP:PORT"))
}

/// Read the optional value of `--mcp-listen`.
fn parse_optional_listen(value: &str) -> Result<McpListen, String> {
    if value.is_empty() {
        Ok(McpListen::Default)
    } else {
        parse_listen(value).map(McpListen::Exact)
    }
}

/// Read the value of `--allowed-host`: a host name without port or scheme, for example
/// `kube.lan`.
fn parse_host_name(value: &str) -> Result<String, String> {
    if crate::host::is_host_name(value) {
        Ok(value.to_owned())
    } else {
        Err(format!(
            "'{value}' is not a host name without port or scheme"
        ))
    }
}

/// Read the value of `--ignore`: a valid glob. The text stays as given.
fn parse_ignore(value: &str) -> Result<String, String> {
    NamePatterns::new(&[value])
        .map(|_| value.to_owned())
        .map_err(|_| format!("'{value}' is not a valid glob"))
}

/// Read the value of `--ignore` with a localized error.
fn parse_ignore_for(language: Language, value: &str) -> Result<String, String> {
    parse_ignore(value).map_err(|_| cli_text(language, "ignore-invalid").replace("{value}", value))
}

/// Read the value of `--max-depth`: a whole number of 1 or more.
fn parse_max_depth(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|depth| *depth >= 1)
        .ok_or_else(|| format!("'{value}' is not a whole number of 1 or more"))
}

/// Read the value of `--max-depth` with a localized error.
fn parse_max_depth_for(language: Language, value: &str) -> Result<usize, String> {
    parse_max_depth(value)
        .map_err(|_| cli_text(language, "max-depth-invalid").replace("{value}", value))
}

/// Return the parser of `--lang`. Help and errors list the language codes.
fn language_parser() -> impl TypedValueParser<Value = Language> {
    PossibleValuesParser::new(Language::ALL.map(Language::code))
        .try_map(|code| code.parse::<Language>())
}

/// Return the parser of `--theme`. Help and errors list the modes.
fn theme_parser() -> impl TypedValueParser<Value = ThemeMode> {
    PossibleValuesParser::new(ThemeMode::ALL.map(ThemeMode::word))
        .try_map(|word| word.parse::<ThemeMode>())
}
