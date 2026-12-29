//! Write the shell completions of `kubesmith` and `kubesmith-gui` into the
//! folder of the only argument: bash, elvish, fish, PowerShell and zsh.
//!
//! ```text
//! cargo run --package kubesmith-core --example completions -- target/completions
//! ```

use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

use clap_complete::Shell;
use kubesmith_core::cli::{gui_command, kubesmith_command};
use kubesmith_core::i18n::Language;

/// The shells that get a completion script.
const SHELLS: [Shell; 5] = [
    Shell::Bash,
    Shell::Elvish,
    Shell::Fish,
    Shell::PowerShell,
    Shell::Zsh,
];

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(out_dir), None) = (args.next(), args.next()) else {
        eprintln!("usage: completions OUT_DIR");
        return ExitCode::from(2);
    };
    match write_completions(Path::new(&out_dir)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("completions: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Write the completion script of each application for each shell into
/// `out_dir`, and print the path of each file.
fn write_completions(out_dir: &Path) -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(out_dir)?;
    for language in Language::ALL {
        let language_dir = out_dir.join(language.code());
        std::fs::create_dir_all(&language_dir)?;
        for mut command in [kubesmith_command(language), gui_command(language)] {
            let name = command.get_name().to_owned();
            for shell in SHELLS {
                let path = clap_complete::generate_to(shell, &mut command, &name, &language_dir)?;
                println!("{}", path.display());
            }
        }
    }
    Ok(())
}
