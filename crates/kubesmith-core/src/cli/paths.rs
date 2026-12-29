use std::path::PathBuf;

use clap::error::ErrorKind;
use clap::{Arg, ArgAction, ArgMatches, Args, Command, FromArgMatches, value_parser};

/// A path supplied by a local host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliPath {
    File(PathBuf),
    Folder(PathBuf),
    Positional(PathBuf),
}

impl CliPath {
    fn arg_id(&self) -> &'static str {
        match self {
            Self::File(_) => "files",
            Self::Folder(_) => "dirs",
            Self::Positional(_) => "paths",
        }
    }
}

/// Paths in command-line order. For explicit inputs, the caller supplies the order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliPaths(pub Vec<CliPath>);

impl Args for CliPaths {
    fn augment_args(cmd: Command) -> Command {
        cmd.arg(
            Arg::new("files")
                .short('f')
                .long("file")
                .value_name("FILE")
                .value_parser(value_parser!(PathBuf))
                .action(ArgAction::Append)
                .help("Open this kubeconfig file. Repeat the flag for more files"),
        )
        .arg(
            Arg::new("dirs")
                .short('d')
                .long("dir")
                .value_name("DIR")
                .value_parser(value_parser!(PathBuf))
                .action(ArgAction::Append)
                .help("Scan this folder for kubeconfig files. Repeat the flag for more folders"),
        )
        .arg(
            Arg::new("paths")
                .value_name("PATH")
                .value_parser(value_parser!(PathBuf))
                .action(ArgAction::Append)
                .num_args(1..)
                .help("Open these paths. A folder is scanned like --dir, any other path is opened like --file"),
        )
    }

    fn augment_args_for_update(cmd: Command) -> Command {
        Self::augment_args(cmd)
    }
}

impl FromArgMatches for CliPaths {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let kinds = [
            ("files", CliPath::File as fn(PathBuf) -> CliPath),
            ("dirs", CliPath::Folder),
            ("paths", CliPath::Positional),
        ];
        let mut paths = Vec::new();
        for (id, kind) in kinds {
            let values = matches
                .try_get_many::<PathBuf>(id)
                .map_err(|error| clap::Error::raw(ErrorKind::InvalidValue, error.to_string()))?;
            if let Some(values) = values {
                let indices = matches.indices_of(id).into_iter().flatten();
                paths.extend(indices.zip(values.cloned().map(kind)));
            }
        }
        paths.sort_unstable_by_key(|(index, _)| *index);
        Ok(Self(paths.into_iter().map(|(_, path)| path).collect()))
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        let updated = Self::from_arg_matches(matches)?;
        self.0.retain(|path| !matches.contains_id(path.arg_id()));
        self.0.extend(updated.0);
        Ok(())
    }
}
