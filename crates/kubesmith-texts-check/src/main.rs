//! Check that the field help and the core texts are complete in every supported language.
//!
//! By default the command checks the files that `kubesmith-core` embeds at compile time.
//! Use `--ui-locales DIRECTORY` to check only UI files in a separate locales directory.

use std::error::Error;
use std::fmt::Display;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use kubesmith_core::{i18n, schema, validation::placeholder_mismatches};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (lines, success_message) = match (args.next(), args.next(), args.next()) {
        (None, None, None) => (
            embedded_lines(),
            "The field help and the core texts are complete in every language.",
        ),
        (Some(option), Some(directory), None) if option == "--ui-locales" => {
            let lines = match scoped_ui_lines(Path::new(&directory)) {
                Ok(lines) => lines,
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::FAILURE;
                }
            };
            (lines, "The shared UI texts are complete in every language.")
        }
        _ => {
            eprintln!("Usage: kubesmith-texts-check [--ui-locales DIRECTORY]");
            return ExitCode::FAILURE;
        }
    };

    match write_lines(&lines, &mut io::stdout().lock()) {
        Ok(()) if lines.is_empty() => {
            println!("{success_message}");
            ExitCode::SUCCESS
        }
        Ok(()) => {
            eprintln!("Text problems found: {}.", lines.len());
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("cannot write the report: {error}");
            ExitCode::FAILURE
        }
    }
}

fn embedded_lines() -> Vec<String> {
    problem_lines("schema/i18n", schema::missing_help())
        .chain(problem_lines("locales", i18n::missing_texts()))
        .chain(problem_lines("locales", placeholder_mismatches()))
        .collect()
}

fn scoped_ui_lines(directory: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut files = i18n::Language::ALL.map(|_| String::new());
    for (file, language) in files.iter_mut().zip(i18n::Language::ALL) {
        let path = directory.join(language.code()).join("ui.yaml");
        *file = fs::read_to_string(&path).map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", path.display()))
        })?;
    }
    let problems = i18n::ui::check_catalog(files.each_ref().map(String::as_str))?;
    Ok(problem_lines("locales", problems).collect())
}

/// Return one report line for each problem: `source`, a colon and the problem text.
fn problem_lines<P: Display>(source: &str, problems: Vec<P>) -> impl Iterator<Item = String> {
    problems
        .into_iter()
        .map(move |problem| format!("{source}: {problem}"))
}

/// Write each line to `out`.
fn write_lines(lines: &[String], out: &mut impl Write) -> io::Result<()> {
    for line in lines {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use kubesmith_core::i18n::{Language, MissingText, TextProblem};
    use kubesmith_core::schema::{HelpProblem, MissingHelp};

    use super::*;

    #[test]
    fn no_problem_gives_no_line() {
        let problems: Vec<MissingHelp> = Vec::new();
        assert_eq!(problem_lines("schema/i18n", problems).count(), 0);
    }

    #[test]
    fn each_problem_is_one_line_with_its_source_language_and_key() {
        let help = vec![MissingHelp {
            language: Language::Zh,
            path: "Cluster.server".to_owned(),
            problem: HelpProblem::NoEntry,
        }];
        let texts = vec![
            MissingText {
                area: "jwt-claims",
                language: Language::Ru,
                key: "iss".to_owned(),
                problem: TextProblem::NoEntry,
            },
            MissingText {
                area: "jwt-claims",
                language: Language::De,
                key: "x-team".to_owned(),
                problem: TextProblem::UnknownKey,
            },
        ];
        let lines: Vec<String> = problem_lines("schema/i18n", help)
            .chain(problem_lines("locales", texts))
            .collect();
        assert_eq!(
            lines,
            [
                "schema/i18n: zh: Cluster.server: no help entry",
                "locales: jwt-claims: ru: iss: no entry",
                "locales: jwt-claims: de: x-team: the area has no such key",
            ]
        );
    }

    #[test]
    fn write_lines_ends_each_line_with_a_line_break() {
        let mut out = Vec::new();
        write_lines(&["a: b".to_owned(), "c: d".to_owned()], &mut out).unwrap();
        assert_eq!(out, b"a: b\nc: d\n");
    }
}
