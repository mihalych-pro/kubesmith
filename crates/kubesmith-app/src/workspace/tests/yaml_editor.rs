use super::*;
use kubesmith_core::schema::Language;

const YAML: &str = "kind: Config\nclusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n    certificate-authority: ca.pem\n    certificate-authority-data: RklDVElPTklBTA==\nusers: [{name: reader, user: {token: FICTIONAL_TOKEN_MARKER}}]\n";

fn subject(workspace: &Workspace, id: DocumentId) -> FileSubject {
    FileSubject {
        id,
        revision: workspace.document(id).unwrap().revision(),
    }
}

#[test]
fn invalid_yaml_problems_return_a_safe_localized_diagnostic() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace
        .paste(
            "broken.yaml".into(),
            "kind: Config\nclusters: [\n".into(),
            NOW,
        )
        .unwrap();

    let problems = workspace
        .problems(subject(&workspace, id), Language::Ru)
        .unwrap();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, "yaml-syntax");
    assert_eq!(problems[0].field, "yaml:3:1");
    assert!(!problems[0].message.is_empty());
    assert!(!problems[0].message.contains("clusters"));
}

#[test]
fn masked_yaml_preserves_the_underlying_secret_on_apply() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace
        .paste("secrets.yaml".into(), YAML.into(), NOW)
        .unwrap();
    let selected = subject(&workspace, id);
    let view = workspace.yaml_view(selected, Language::Ru).unwrap();
    assert!(!view.text.contains("FICTIONAL_TOKEN_MARKER"));

    let replacement = view.text.replace(
        "https://dev.example.invalid",
        "https://next.example.invalid",
    );
    let review = workspace
        .yaml_review(selected, &replacement, NOW, Language::Ru)
        .unwrap();
    let applied = workspace
        .yaml_apply(selected, &replacement, Some(review.digest), NOW)
        .unwrap();
    assert!(applied.changed);
    assert!(
        history(&workspace, id)
            .model()
            .document()
            .render()
            .contains("FICTIONAL_TOKEN_MARKER")
    );
    assert!(
        history(&workspace, id)
            .model()
            .document()
            .render()
            .contains("https://next.example.invalid")
    );
}

#[test]
fn unmatched_masked_placeholder_is_refused_without_mutation() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace
        .paste("plain.yaml".into(), CONFIG.into(), NOW)
        .unwrap();
    let selected = subject(&workspace, id);
    let replacement = CONFIG.replace("kind: Config", "kind: Config\n# <redacted>");
    let error = workspace
        .yaml_review(selected, &replacement, NOW, Language::En)
        .unwrap_err();
    assert!(matches!(error, OwnerError::Unavailable));
    assert_eq!(
        workspace.document(id).unwrap().revision(),
        selected.revision
    );
}

#[test]
fn quick_fix_requires_the_matching_current_diagnostic() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let id = workspace
        .paste("valid.yaml".into(), CONFIG.into(), NOW)
        .unwrap();
    let selected = subject(&workspace, id);
    assert!(matches!(
        workspace.yaml_quick_fix(selected, 0, "remove-ca", NOW),
        Err(OwnerError::Unavailable)
    ));

    let id = workspace
        .paste("conflict.yaml".into(), YAML.into(), NOW)
        .unwrap();
    let selected = subject(&workspace, id);
    let applied = workspace
        .yaml_quick_fix(selected, 0, "remove-ca-data", NOW)
        .unwrap();
    assert!(applied.changed);
    assert!(
        !history(&workspace, id)
            .model()
            .document()
            .render()
            .contains("certificate-authority-data")
    );
}
