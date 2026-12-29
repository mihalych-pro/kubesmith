//! Write the man pages `kubesmith.1` and `kubesmith-gui.1` into the folder of
//! the only argument.
//!
//! ```text
//! cargo run --package kubesmith-core --example man-pages -- target/man
//! ```

use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

use clap_mangen::Man;
use kubesmith_core::cli::{gui_command, kubesmith_command};
use kubesmith_core::i18n::Language;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(out_dir), None) = (args.next(), args.next()) else {
        eprintln!("usage: man-pages OUT_DIR");
        return ExitCode::from(2);
    };
    match write_man_pages(Path::new(&out_dir)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("man-pages: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Write the man page of each application into `out_dir`, and print the
/// path of each file.
fn write_man_pages(out_dir: &Path) -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(out_dir)?;
    for language in Language::ALL {
        let language_dir = out_dir.join(language.code());
        std::fs::create_dir_all(&language_dir)?;
        for command in [kubesmith_command(language), gui_command(language)] {
            let path = Man::new(command).generate_to(&language_dir)?;
            println!("{}", path.display());
        }
    }
    Ok(())
}
