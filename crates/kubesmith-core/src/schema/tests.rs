use super::*;

/// A schema with three properties and one enum value. Its help paths are `Cluster.proxy-url`,
/// `Cluster.server`, `Exec.mode` and `Exec.mode.enum.Never`.
const TEST_SCHEMA: &str = "\
components:
  schemas:
    Cluster:
      properties:
        server:
          type: string
        proxy-url:
          type: string
    Exec:
      properties:
        mode:
          type: string
          enum: [Never]
";

/// The help paths of `TEST_SCHEMA`, in the order of a help file.
const TEST_PATHS: [&str; 4] = [
    "Cluster.server",
    "Cluster.proxy-url",
    "Exec.mode",
    "Exec.mode.enum.Never",
];

/// Return a complete help file of `language`. Each field names the language and the path.
fn help_text(language: Language) -> String {
    let mut text = format!("# Help of {language}.\n");
    for path in TEST_PATHS {
        text.push_str(&format!(
            "{path}:\n  title: {language} title of {path}\n  hint: {language} hint\n  \
             description: {language} description\n  example: {language} example\n"
        ));
    }
    text
}

/// Return complete help files of all languages, in the order of `Language::ALL`.
fn help_texts() -> [String; 5] {
    Language::ALL.map(help_text)
}

/// Read `TEST_SCHEMA` with the help files `texts`.
fn catalog(texts: &[String; 5]) -> Catalog {
    Catalog::parse(TEST_SCHEMA, texts.each_ref().map(String::as_str)).unwrap()
}

/// Return `text` with the key of the entry `path` changed to `new_key`.
fn rename_entry(text: &str, path: &str, new_key: &str) -> String {
    let old = format!("\n{path}:\n");
    assert_eq!(
        text.matches(&old).count(),
        1,
        "entry {path} is in the text once"
    );
    text.replacen(&old, &format!("\n{new_key}:\n"), 1)
}

/// Return `text` with the field `field` of the entry `path` set to an empty string.
fn empty_field(text: &str, path: &str, field: HelpField) -> String {
    let entry_start = text
        .find(&format!("\n{path}:\n"))
        .expect("entry is in the text");
    let line_start = entry_start
        + text[entry_start..]
            .find(&format!("\n  {}: ", field.key()))
            .expect("field is in the entry")
        + 1;
    let line_end = line_start + text[line_start..].find('\n').expect("line has an end");
    format!(
        "{}  {}: \"\"{}",
        &text[..line_start],
        field.key(),
        &text[line_end..]
    )
}

#[test]
fn complete_help_files_have_no_problem() {
    assert_eq!(catalog(&help_texts()).missing_help(), []);
}

#[test]
fn a_removed_entry_is_reported_with_language_and_path() {
    let mut texts = help_texts();
    texts[Language::Ru.index()] = rename_entry(
        &texts[Language::Ru.index()],
        "Cluster.server",
        "Removed.entry",
    );

    let problems = catalog(&texts).missing_help();

    assert_eq!(
        problems,
        [
            MissingHelp {
                language: Language::Ru,
                path: "Cluster.server".to_owned(),
                problem: HelpProblem::NoEntry,
            },
            MissingHelp {
                language: Language::Ru,
                path: "Removed.entry".to_owned(),
                problem: HelpProblem::UnknownPath,
            },
        ]
    );
    assert_eq!(problems[0].to_string(), "ru: Cluster.server: no help entry");
    assert_eq!(
        problems[1].to_string(),
        "ru: Removed.entry: the schema has no such path"
    );
}

#[test]
fn an_emptied_field_is_reported_with_language_path_and_field() {
    let mut texts = help_texts();
    texts[Language::De.index()] = empty_field(
        &texts[Language::De.index()],
        "Cluster.server",
        HelpField::Hint,
    );

    let problems = catalog(&texts).missing_help();

    assert_eq!(
        problems,
        [MissingHelp {
            language: Language::De,
            path: "Cluster.server".to_owned(),
            problem: HelpProblem::EmptyFields(vec![HelpField::Hint]),
        }]
    );
    assert_eq!(
        problems[0].to_string(),
        "de: Cluster.server: empty fields: hint"
    );
}

#[test]
fn a_path_without_help_in_any_file_is_reported_once_per_language() {
    let texts = help_texts().map(|text| rename_entry(&text, "Exec.mode.enum.Never", "Other"));

    let problems: Vec<MissingHelp> = catalog(&texts)
        .missing_help()
        .into_iter()
        .filter(|problem| problem.problem == HelpProblem::NoEntry)
        .collect();

    let languages: Vec<Language> = problems.iter().map(|problem| problem.language).collect();
    assert_eq!(languages, Language::ALL);
    assert!(
        problems
            .iter()
            .all(|problem| problem.path == "Exec.mode.enum.Never")
    );
}

#[test]
fn help_returns_the_entry_of_the_language() {
    let catalog = catalog(&help_texts());

    for language in Language::ALL {
        let found = catalog.help("Cluster.server", language).expect("entry");
        assert_eq!(found.title, format!("{language} title of Cluster.server"));
        assert!(found.is_complete());
    }
}

#[test]
fn help_falls_back_to_english_when_the_language_has_no_entry() {
    let mut texts = help_texts();
    texts[Language::Ru.index()] = rename_entry(
        &texts[Language::Ru.index()],
        "Cluster.server",
        "Removed.entry",
    );
    let catalog = catalog(&texts);

    let found = catalog
        .help("Cluster.server", Language::Ru)
        .expect("fallback");

    assert_eq!(found.title, "en title of Cluster.server");
    assert_eq!(
        catalog
            .help("Cluster.proxy-url", Language::Ru)
            .unwrap()
            .title,
        "ru title of Cluster.proxy-url"
    );
}

#[test]
fn help_falls_back_to_english_when_the_entry_has_an_empty_field() {
    let mut texts = help_texts();
    texts[Language::De.index()] =
        empty_field(&texts[Language::De.index()], "Exec.mode", HelpField::Title);
    let catalog = catalog(&texts);

    let found = catalog.help("Exec.mode", Language::De).expect("fallback");

    assert_eq!(found.title, "en title of Exec.mode");
    assert!(found.is_complete());
}

#[test]
fn help_is_none_when_english_has_no_entry() {
    let mut texts = help_texts();
    texts[Language::En.index()] =
        rename_entry(&texts[Language::En.index()], "Exec.mode", "Removed.entry");
    texts[Language::Zh.index()] =
        empty_field(&texts[Language::Zh.index()], "Exec.mode", HelpField::Title);
    let catalog = catalog(&texts);

    assert_eq!(catalog.help("Exec.mode", Language::En), None);
    assert_eq!(catalog.help("Exec.mode", Language::Zh), None);
}

#[test]
fn help_returns_none_for_an_unknown_path() {
    assert_eq!(help("Cluster.no-such-field", Language::En), None);
    assert_eq!(help("Cluster.no-such-field", Language::Zh), None);
}

#[test]
fn a_broken_help_file_names_its_language() {
    let mut texts = help_texts();
    texts[Language::Es.index()] = "A.b: [unclosed\n".to_owned();

    let error = Catalog::parse(TEST_SCHEMA, texts.each_ref().map(String::as_str)).unwrap_err();

    assert!(matches!(
        error,
        CatalogError::Help {
            language: Language::Es,
            ..
        }
    ));
    assert!(error.to_string().starts_with("help file es: "), "{error}");
}

#[test]
fn a_broken_schema_is_an_error() {
    let texts = help_texts();

    let error = Catalog::parse("components: [", texts.each_ref().map(String::as_str)).unwrap_err();

    assert!(matches!(error, CatalogError::Schema(_)));
    assert!(
        error.to_string().starts_with("kubeconfig schema: "),
        "{error}"
    );
}
