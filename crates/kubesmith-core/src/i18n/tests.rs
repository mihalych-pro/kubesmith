use super::*;
use crate::validation;

/// An area with complete English and Chinese files and one problem in each other language:
/// Russian has no `beta`, Spanish has an empty `description` of `alpha`, German has the
/// unknown key `gamma`.
static TEST_AREA: Area = Area {
    name: "test-area",
    keys: &["alpha", "beta"],
    fields: &["title", "description"],
    texts: [
        "alpha:\n  title: Alpha\n  description: First.\nbeta:\n  title: Beta\n  description: Second.\n",
        "alpha:\n  title: Альфа\n  description: Первый.\n",
        "alpha:\n  title: Alfa\n  description: ''\nbeta:\n  title: Beta\n  description: Segundo.\n",
        "alpha:\n  title: Alpha\n  description: Erster.\nbeta:\n  title: Beta\n  description: Zweiter.\ngamma:\n  title: Gamma\n  description: Dritter.\n",
        "alpha:\n  title: 阿尔法\n  description: 第一。\nbeta:\n  title: 贝塔\n  description: 第二。\n",
    ],
};

/// An area whose English file has no entry for one of its keys.
static NO_ENGLISH_AREA: Area = Area {
    name: "no-english",
    keys: &["alpha"],
    fields: &["title"],
    texts: ["{}", "alpha:\n  title: ''\n", "{}", "{}", "{}"],
};

fn test_texts(area: &'static Area) -> AreaTexts {
    AreaTexts::parse(area, area.texts).unwrap()
}

fn title(entry: Option<&Entry>) -> Option<&str> {
    entry.and_then(|entry| entry.field("title"))
}

#[test]
fn text_of_an_unknown_area_or_key_is_none() {
    assert!(text("no-such-area", "iss", Language::En).is_none());
    assert!(text("jwt-claims", "x-team", Language::En).is_none());
}

#[test]
fn missing_texts_lists_each_problem_with_area_language_and_key() {
    let problems = test_texts(&TEST_AREA).missing_texts();
    let expected = [
        (Language::Ru, "beta", TextProblem::NoEntry),
        (
            Language::Es,
            "alpha",
            TextProblem::EmptyFields(vec!["description"]),
        ),
        (Language::De, "gamma", TextProblem::UnknownKey),
    ]
    .map(|(language, key, problem)| MissingText {
        area: "test-area",
        language,
        key: key.to_owned(),
        problem,
    });
    assert_eq!(problems, expected);
}

#[test]
fn a_missing_text_names_area_language_and_key() {
    let problems = test_texts(&TEST_AREA).missing_texts();
    let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert_eq!(
        lines,
        [
            "test-area: ru: beta: no entry",
            "test-area: es: alpha: empty fields: description",
            "test-area: de: gamma: the area has no such key",
        ]
    );
}

#[test]
fn text_returns_the_entry_of_the_language_when_it_is_complete() {
    let texts = test_texts(&TEST_AREA);
    assert_eq!(title(texts.text("alpha", Language::Ru)), Some("Альфа"));
    assert_eq!(title(texts.text("beta", Language::Zh)), Some("贝塔"));
}

#[test]
fn text_falls_back_to_english_for_a_missing_entry() {
    let texts = test_texts(&TEST_AREA);
    assert_eq!(title(texts.text("beta", Language::Ru)), Some("Beta"));
    assert_eq!(
        texts
            .text("beta", Language::Ru)
            .unwrap()
            .field("description"),
        Some("Second.")
    );
}

#[test]
fn text_falls_back_to_english_for_an_entry_with_an_empty_field() {
    let texts = test_texts(&TEST_AREA);
    let entry = texts.text("alpha", Language::Es).unwrap();
    assert_eq!(entry.field("title"), Some("Alpha"));
    assert_eq!(entry.field("description"), Some("First."));
}

#[test]
fn text_is_none_when_english_has_no_entry() {
    let texts = test_texts(&NO_ENGLISH_AREA);
    assert!(texts.text("alpha", Language::Ru).is_none());
    assert!(texts.text("alpha", Language::En).is_none());
}

#[test]
fn a_known_key_without_an_entry_in_any_file_is_listed_per_language() {
    let problems = test_texts(&NO_ENGLISH_AREA).missing_texts();
    let languages: Vec<Language> = problems.iter().map(|problem| problem.language).collect();
    assert_eq!(languages, Language::ALL);
    assert_eq!(problems[1].problem, TextProblem::EmptyFields(vec!["title"]));
}

#[test]
fn a_field_with_only_white_space_counts_as_empty() {
    static BLANK_AREA: Area = Area {
        name: "blank-area",
        keys: &["alpha"],
        fields: &["title", "description"],
        texts: [
            "alpha:\n  title: Alpha\n  description: First.\n",
            "alpha:\n  title: Альфа\n  description: \" \\t \"\n",
            "alpha:\n  title: Alfa\n  description: Primero.\n",
            "alpha:\n  title: Alpha\n  description: Erster.\n",
            "alpha:\n  title: 阿尔法\n  description: 第一。\n",
        ],
    };
    let texts = test_texts(&BLANK_AREA);
    assert_eq!(
        texts.missing_texts(),
        [MissingText {
            area: "blank-area",
            language: Language::Ru,
            key: "alpha".to_owned(),
            problem: TextProblem::EmptyFields(vec!["description"]),
        }]
    );
    assert_eq!(title(texts.text("alpha", Language::Ru)), Some("Alpha"));
}

#[test]
fn read_file_keeps_fields_and_drops_null_fields() {
    let entries = read_file("a:\n  title: T\n  description:\n").unwrap();
    assert_eq!(entries["a"].field("title"), Some("T"));
    assert_eq!(entries["a"].field("description"), None);
}

#[test]
fn read_file_removes_the_final_line_break_of_block_scalars() {
    let text = "a:\n  folded: >\n    one\n    two\n  literal: |\n    x\n    y\n";
    let entries = read_file(text).unwrap();
    assert_eq!(entries["a"].field("folded"), Some("one two"));
    assert_eq!(entries["a"].field("literal"), Some("x\ny"));
}

#[test]
fn read_file_refuses_a_duplicate_key() {
    assert!(read_file("a:\n  title: one\na:\n  title: two\n").is_err());
}

#[test]
fn read_file_refuses_an_entry_that_is_not_a_map() {
    assert!(read_file("a: text\n").is_err());
}

#[test]
fn a_broken_file_error_names_its_path() {
    static BROKEN: Area = Area {
        name: "broken",
        keys: &[],
        fields: &[],
        texts: ["{}", "{}", "a: [\n", "{}", "{}"],
    };
    let error = AreaTexts::parse(&BROKEN, BROKEN.texts).unwrap_err();
    assert!(error.to_string().starts_with("locales/es/broken.yaml: "));
}

#[test]
fn a_diagnostic_without_a_german_entry_is_named_with_de() {
    let entries = |skip: &str| -> &'static str {
        validation::MESSAGE_KEYS
            .iter()
            .filter(|key| **key != skip)
            .map(|key| format!("{key}:\n  message: Text of {{value}}.\n"))
            .collect::<String>()
            .leak()
    };
    let complete = entries("");
    let mut texts = [complete; 5];
    texts[Language::De.index()] = entries("tls-insecure-with-ca");
    let area = Box::leak(Box::new(Area {
        name: validation::AREA,
        keys: &validation::MESSAGE_KEYS,
        fields: &[validation::MESSAGE_FIELD],
        texts,
    }));
    let lines: Vec<String> = test_texts(area)
        .missing_texts()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(lines, ["diagnostics: de: tls-insecure-with-ca: no entry"]);
}

fn sample_ui_texts() -> AreaTexts {
    static AREA: Area = Area {
        name: ui::AREA,
        keys: &["example"],
        fields: ui::FIELDS,
        texts: [""; 5],
    };
    AreaTexts::parse(
        &AREA,
        [
            "example:\n  label: '{name}, {count}'\n  help: 'Details: {reason}'\n",
            "example:\n  label: '{count}, {name}, {name}'\n  help: 'Подробности: {reason}'\n",
            "example:\n  label: '{name}, {reason}'\n  help: 'Detalles: {count}'\n",
            "example:\n  label: '{name}: {anzahl}'\n  help: ' '\n",
            "example:\n  label: '{name}，{count}'\n  help: '详细信息：{reason}'\n",
        ],
    )
    .unwrap()
}

#[test]
fn ui_lookup_renders_a_translation_and_falls_back_to_the_complete_english_entry() {
    let texts = sample_ui_texts();
    let args = [("name", "demo {count}"), ("count", "25")];
    let translated = texts.text("example", Language::Ru).unwrap();
    assert_eq!(
        interpolate(translated.field("label").unwrap(), &args),
        "25, demo {count}, demo {count}"
    );

    let fallback = texts.text("example", Language::De).unwrap();
    assert_eq!(
        interpolate(fallback.field("label").unwrap(), &args),
        "demo {count}, 25"
    );
    assert_eq!(fallback.field("help"), Some("Details: {reason}"));
}

#[test]
fn ui_check_compares_placeholder_sets_per_field_before_fallback() {
    let lines: Vec<String> = sample_ui_texts()
        .missing_texts()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        lines,
        [
            "ui: es: example: label: placeholders {name}, {reason}, expected {count}, {name}",
            "ui: es: example: help: placeholders {count}, expected {reason}",
            "ui: de: example: empty fields: help",
            "ui: de: example: label: placeholders {anzahl}, {name}, expected {count}, {name}",
        ]
    );
}
