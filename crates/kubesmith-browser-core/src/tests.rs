use super::*;
use serde_json::{Value, json};

const TOKEN: &str = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJ6IjoiZmljdGlvbmFsLWNsYWltIiwic3ViIjoiZmljdGlvbmFsLXVzZXIiLCJleHAiOjE5MDAwMDAwMDB9.";
const CONFIG: &str = "apiVersion: v1
kind: Config
clusters:
- name: server
  cluster:
    server: https://fictional.example
users:
- name: user
  user:
    token: TOKEN
contexts:
- name: demo
  context: {user: user, cluster: server}
x-extra: retained
";

fn result(editor: &BrowserWorkspace, command: &str, args: Value, seconds: f64) -> Value {
    serde_json::from_str(&editor.call(command, &args.to_string(), seconds)).unwrap()
}

fn run(editor: &BrowserWorkspace, command: &str, args: Value) -> Value {
    let reply = result(editor, command, args, 1_800_000_000.0);
    assert_eq!(reply.get("error"), None, "{command}");
    reply["ok"].clone()
}

fn snapshot(editor: &BrowserWorkspace) -> Value {
    run(editor, "snapshot", json!({}))
}

fn upload(editor: &BrowserWorkspace, text: &str) -> Value {
    let args = json!({
        "workspaceId": snapshot(editor)["workspaceId"], "displayName": "demo.yaml",
        "text": text, "acknowledgeShared": true,
    });
    let id = run(editor, "upload", args);
    let doc = snapshot(editor)["documents"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(doc["id"], id);
    doc
}

fn subject(doc: &Value) -> Value {
    json!({"id":doc["id"],"revision":doc["revision"]})
}

fn entry(doc: &Value, collection: &str) -> Value {
    doc["entries"][collection]["rows"][0]["id"].clone()
}

#[test]
fn independent_workspaces_keep_document_identity_history_and_the_first_filename() {
    let editor = BrowserWorkspace::new(None).unwrap();
    let other = BrowserWorkspace::new(None).unwrap();
    let start = snapshot(&editor);
    assert_ne!(start["workspaceId"], snapshot(&other)["workspaceId"]);
    let text = CONFIG.replace("TOKEN", TOKEN);
    let first = upload(&editor, &text);
    let second = upload(&editor, &text);
    assert_eq!(first["displayName"], "demo.yaml");
    assert_eq!(second["displayName"], "demo (2).yaml");
    let selection = json!({"subject":subject(&first),"entry":entry(&first,"contexts")});
    assert_eq!(
        run(&editor, "context/detail", selection.clone())["canSetCurrent"],
        true
    );
    assert_eq!(
        run(&editor, "context/set_current", selection.clone())["kind"],
        "applied"
    );
    for instance in [&editor, &other] {
        assert!(
            result(instance, "context/set_current", selection.clone(), 0.0)["error"].is_object()
        );
    }
    let edited = snapshot(&editor);
    assert_eq!(edited["documents"][1], second);
    let undo = run(
        &editor,
        "cluster/undo",
        json!({"subject":subject(&edited["documents"][0])}),
    );
    assert_eq!(undo["canRedo"], true);
    assert_eq!(run(&editor, "dump", json!({}))[0]["text"], text);
    let redo = run(&editor, "yaml/redo", json!({"subject":undo["subject"]}));
    assert_eq!(redo["changed"], true);
    let batch = run(
        &editor,
        "changes",
        json!({"workspaceId":start["workspaceId"],"cursor":start["cursor"]}),
    );
    assert!(!batch["batches"].as_array().unwrap().is_empty());
    let mut remove = json!({"documentId":second["id"], "revision":second["revision"], "confirmForEveryone":false});
    assert!(result(&editor, "remove", remove.clone(), 0.0)["error"].is_object());
    remove["confirmForEveryone"] = json!(true);
    run(&editor, "remove", remove);
    assert_eq!(snapshot(&editor)["documents"].as_array().unwrap().len(), 1);
    assert!(snapshot(&other)["documents"].as_array().unwrap().is_empty());
}

#[test]
fn metadata_masks_the_token_and_only_explicit_disclosures_return_it() {
    let editor = BrowserWorkspace::new(None).unwrap();
    let text = CONFIG.replace("TOKEN", TOKEN);
    let doc = upload(&editor, &text);
    let user = json!({"subject":subject(&doc),"entry":entry(&doc,"users")});
    let details = run(&editor, "user/detail", user.clone());
    assert_eq!(details["tokenJwt"], true);
    let view = run(&editor, "yaml/view", json!({"subject":subject(&doc)}));
    assert!(view["text"].as_str().unwrap().contains("x-extra"));
    for result in [snapshot(&editor), details, view] {
        assert!(!result.to_string().contains(TOKEN));
    }
    let mut reveal = user.clone();
    reveal["field"] = json!({"kind":"token"});
    assert_eq!(run(&editor, "user/reveal", reveal)["value"], TOKEN);
    let mut inspect = user;
    inspect["inspection"] = json!({"kind":"jwt-summary", "field":{"kind":"token"}});
    for (time, status) in [(1_800_000_000.0, "valid"), (2_000_000_000.0, "expired")] {
        assert_eq!(
            result(&editor, "user/inspect", inspect.clone(), time)["ok"]["summary"]["status"],
            status
        );
    }
    let mut request = json!({"documentId":doc["id"],"revision":doc["revision"],"mode":"redacted","filename":"result.yaml"});
    let masked = run(&editor, "download", request.clone());
    assert!(
        masked["text"]
            .as_str()
            .is_some_and(|s| !s.contains(TOKEN) && s.contains("x-extra"))
    );
    request["mode"] = json!("full");
    assert_eq!(run(&editor, "download", request)["text"], text);
}

#[test]
fn forms_share_changes_with_links_and_lossless_yaml() {
    let editor = BrowserWorkspace::new(None).unwrap();
    let first = upload(&editor, CONFIG);
    let cluster = entry(&first, "clusters");
    let detail = run(
        &editor,
        "cluster/detail",
        json!({"subject":subject(&first),"entry":cluster}),
    );
    assert_eq!(detail["server"]["value"], "https://fictional.example");
    let updated = run(
        &editor,
        "cluster/apply",
        json!({
            "subject":subject(&first),"target":{"kind":"existing","entry":cluster},
            "draft":{"server":{"kind":"set","value":"https://changed.example"}}
        }),
    );
    assert_eq!(updated["kind"], "applied");
    let second = &snapshot(&editor)["documents"][0];
    let new_user = run(
        &editor,
        "user/apply",
        json!({
            "subject":subject(second),"target":{"kind":"new"},
            "draft":{"text":[{"field":"name","change":{"kind":"set","value":"guest"}}]}
        }),
    );
    assert_eq!(new_user["kind"], "applied");
    let third = &snapshot(&editor)["documents"][0];
    let server = entry(third, "clusters");
    let user = new_user["entry"].clone();
    let suggestion = run(
        &editor,
        "context/suggest_name",
        json!({"subject":subject(third),"server":server,"user":user}),
    );
    assert!(suggestion.is_object());
    let created = run(
        &editor,
        "context/apply",
        json!({
            "subject":subject(third),"target":{"kind":"new"},
            "draft":{"server":server,"user":user,"name":"guest-context"}
        }),
    );
    assert_eq!(created["kind"], "applied");
    let current = &snapshot(&editor)["documents"][0];
    let links = run(
        &editor,
        "context/links",
        json!({"subject":subject(current)}),
    );
    assert_eq!(links["contexts"].as_array().unwrap().len(), 2);
    let bytes = run(&editor, "dump", json!({}));
    let text = bytes[0]["text"].as_str().unwrap();
    for field in [
        "guest-context",
        "https://changed.example",
        "x-extra: retained",
    ] {
        assert!(text.contains(field));
    }
}

#[test]
fn invalid_yaml_stays_private_and_reports_syntax_problems() {
    let editor = BrowserWorkspace::new(None).unwrap();
    let invalid = "clusters: [fictional-secret";
    let doc = upload(&editor, invalid);
    assert!(!snapshot(&editor).to_string().contains("fictional-secret"));
    let problems = run(&editor, "yaml/problems", json!({"subject":subject(&doc)}));
    assert!(!problems["problems"].as_array().unwrap().is_empty());
    assert!(!problems.to_string().contains("fictional-secret"));
    assert_eq!(run(&editor, "dump", json!({}))[0]["text"], invalid);
    assert_eq!(problems["problems"][0]["code"], "yaml-syntax");
}

#[test]
fn reviewed_yaml_preserves_masked_secrets_and_requires_the_current_digest() {
    let editor = BrowserWorkspace::new(None).unwrap();
    let doc = upload(&editor, CONFIG);
    let view = run(&editor, "yaml/view", json!({"subject":subject(&doc)}));
    let text = view["text"]
        .as_str()
        .unwrap()
        .replace("fictional.example", "next.example");
    assert!(!text.contains("TOKEN"));
    let mut replace = json!({"subject":subject(&doc),"text":text});
    assert!(result(&editor, "yaml/apply", replace.clone(), 0.0)["error"].is_object());
    let review = run(&editor, "yaml/review", replace.clone());
    replace["reviewDigest"] = review["digest"].clone();
    assert_eq!(run(&editor, "yaml/apply", replace)["changed"], true);
    let contents = run(&editor, "dump", json!({}));
    let saved = contents[0]["text"].as_str().unwrap();
    assert!(saved.contains("TOKEN"));
    assert!(saved.contains("next.example"));
}

#[test]
fn settings_use_the_shared_draft_and_restore_without_replacing_documents() {
    let editor = BrowserWorkspace::new(None).unwrap();
    let doc = upload(&editor, CONFIG);
    let detail = run(&editor, "settings/detail", json!({}));
    let set = run(
        &editor,
        "settings/set",
        json!({
            "revision":detail["revision"],"key":"language","value":{"kind":"language","value":"ru"}
        }),
    );
    let args = json!({"revision":set["revision"]});
    let preview = run(&editor, "settings/preview", args.clone());
    assert_eq!(run(&editor, "settings/dump", json!({})), "");
    let applied = run(&editor, "settings/apply", args);
    assert_eq!(applied["settings"]["language"]["value"], "ru");
    let toml = run(&editor, "settings/dump", json!({}));
    assert_eq!(preview["preview"], toml);
    let restored = BrowserWorkspace::new(Some(toml.as_str().unwrap().to_owned())).unwrap();
    assert_eq!(
        run(&restored, "settings/detail", json!({}))["settings"],
        applied["settings"]
    );
    let invalid = "[web]\npassword='fictional-secret'\n";
    assert!(BrowserWorkspace::new(Some(invalid.into())).is_err());
    let failed = result(&editor, "settings/restore", json!({"toml":invalid}), 0.0);
    assert!(failed["error"].is_object());
    assert!(!failed.to_string().contains("fictional-secret"));
    assert_eq!(run(&editor, "settings/dump", json!({})), toml);
    run(&editor, "settings/restore", json!({"toml":""}));
    assert_eq!(snapshot(&editor)["documents"][0], doc);
}

#[test]
fn download_requires_the_right_review_and_quick_fix_invalidates_it() {
    let editor = BrowserWorkspace::new(None).unwrap();
    let text = CONFIG.replace("    server:", "    certificate-authority: ca.pem\n    certificate-authority-data: RklDVElPTklBTA==\n    server:");
    let doc = upload(&editor, &text);
    let mut download = json!({"documentId":doc["id"], "revision":doc["revision"], "mode":"redacted", "filename":"download.yaml"});
    let review = run(&editor, "download", download.clone());
    assert!(review["errorCount"].as_u64().unwrap() > 0);
    download["acknowledgement"] = review;
    assert!(
        !run(&editor, "download", download.clone())["text"]
            .as_str()
            .unwrap()
            .contains("TOKEN")
    );
    download["mode"] = json!("full");
    assert!(result(&editor, "download", download.clone(), 0.0)["error"].is_object());
    let fix = json!({"subject":subject(&doc),"cluster":0,"fix":"remove-ca-data"});
    assert_eq!(run(&editor, "yaml/quick_fix", fix)["changed"], true);
    download["mode"] = json!("redacted");
    assert!(result(&editor, "download", download, 0.0)["error"].is_object());
}

#[test]
fn user_presets_use_the_shared_catalog_and_create_a_preview() {
    let editor = BrowserWorkspace::new(None).unwrap();
    let doc = upload(&editor, CONFIG);
    let catalog = run(&editor, "user/presets", json!({}));
    assert!(
        catalog
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == "aws-eks")
    );
    let preview = run(
        &editor,
        "user/preset",
        json!({
            "subject":subject(&doc),"target":{"kind":"new"},
            "preset":{"id":"aws-eks","parameters":[{"id":"eks-cluster-name","value":"demo"},{"id":"aws-region","value":"eu-west-1"}]}
        }),
    );
    assert!(!preview["arguments"].as_array().unwrap().is_empty());
    assert_eq!(snapshot(&editor)["documents"][0], doc);
}

#[test]
fn diagnostics_use_the_tab_language_without_changing_system_settings() {
    use kubesmith_core::i18n::{self, Language};

    let editor = BrowserWorkspace::new(None).unwrap();
    let doc = upload(&editor, "kind: Config\napiVersion: v1\nclusters: [\n");
    let requested = json!({"subject":subject(&doc)});
    let check = |editor: &BrowserWorkspace, expected: Language| {
        let message = i18n::text("workspace", "invalid-syntax", expected)
            .unwrap()
            .field("message")
            .unwrap();
        let problems = run(editor, "yaml/problems", requested.clone());
        assert_eq!(problems["problems"][0]["message"], message);
        let view = run(editor, "yaml/view", requested.clone());
        assert_eq!(view["syntaxMessage"], message);
    };
    for (locale, language) in [
        ("ru-RU", Language::Ru),
        ("de-DE", Language::De),
        ("es-MX", Language::Es),
        ("zh-Hans-CN", Language::Zh),
        ("fr-CA", Language::En),
    ] {
        editor.set_system_language(locale);
        check(&editor, language);
        assert_eq!(snapshot(&editor)["settings"]["language"]["value"], "system");
        assert_eq!(run(&editor, "settings/dump", json!({})), "");
    }
    let toml = "[general]\nlanguage='es'\n";
    run(&editor, "settings/restore", json!({"toml":toml}));
    editor.set_system_language("de-DE");
    check(&editor, Language::Es);
    assert_eq!(run(&editor, "settings/dump", json!({})), toml);
    run(&editor, "settings/restore", json!({"toml":""}));
    check(&editor, Language::De);
}
