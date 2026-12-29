use super::*;
use crate::{commands::user::finish_pick, picker::UserMaterial};
use kubesmith_app::commands::UserContext;

const CLAIM: &str = "fictional-user-claim";
const JWT: &str = concat!(
    "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.",
    "eyJzdWIiOiJmaWN0aW9uYWwtdXNlci1jbGFpbSIsImV4cCI6MTgwMDAwMDAwMH0.",
    "ZmljdGlvbmFsLXNpZ25hdHVyZQ"
);

fn original() -> String {
    format!("kind: Config\nusers:\n- name: first\n  user: {{token: {JWT}}}\n")
}

fn safe(error: Value) {
    assert_eq!(error["kind"], "invalid-input");
    assert_eq!(error.as_object().unwrap().len(), 2);
    assert!(error["message"].is_string());
    assert!(!error.to_string().contains(CLAIM));
    assert!(!error.to_string().contains(JWT));
}

#[test]
fn user_editor_ipc_registry_keeps_summary_payload_and_reveal_separate() {
    let home = Home::new();
    home.write("home/.kube/config", &original());
    let owner = home.owner();
    let client = Client::new(&owner);
    let initial = client.snapshot();
    for command in [
        "user_detail",
        "user_apply",
        "user_inspect",
        "user_reveal",
        "user_preset",
        "user_preset_catalog",
        "user_pick_material",
    ] {
        for body in [
            json!({"path":CLAIM}),
            json!([CLAIM]),
            json!(CLAIM),
            Value::Null,
        ] {
            safe(client.call(command, body).unwrap_err());
        }
        safe(
            invoke(
                &client.window,
                command,
                InvokeBody::Raw(CLAIM.as_bytes().to_vec()),
            )
            .unwrap_err(),
        );
    }

    let catalog = client.call("user_preset_catalog", json!({})).unwrap();
    assert_eq!(catalog.as_array().unwrap().len(), 8);
    let entry = &initial["documents"][0]["entries"]["users"]["rows"][0]["id"];
    let subject = client.subject();
    let mut args = json!({"subject":subject,"entry":entry});
    let detail = client.call("user_detail", args.clone()).unwrap();
    assert!(!detail.to_string().contains(JWT));
    assert!(!detail.to_string().contains(CLAIM));
    let preset = json!({"subject":subject,"target":{"kind":"existing","entry":entry},
        "preset":{"id":"custom","parameters":[]}});
    let preview = client.call("user_preset", preset).unwrap();
    assert_eq!(preview["replacesExec"], false);
    args["inspection"] = json!({"kind":"jwt-summary","field":{"kind":"token"}});
    let summary = client.call("user_inspect", args.clone()).unwrap();
    assert_eq!(summary["summary"]["signature"], "unverified");
    assert!(!summary.to_string().contains(CLAIM));
    assert!(!summary.to_string().contains(JWT));
    args["inspection"]["kind"] = json!("jwt-payload");
    let payload = client.call("user_inspect", args.clone()).unwrap();
    assert_eq!(payload["payload"]["claims"][0]["value"], CLAIM);
    assert!(!payload.to_string().contains(JWT));
    assert!(!payload.to_string().contains("ZmljdGlvbmFsLXNpZ25hdHVyZQ"));
    let reveal = json!({"subject":subject,"entry":entry,"field":{"kind":"token"}});
    assert_eq!(
        client.call("user_reveal", reveal.clone()).unwrap()["value"],
        JWT
    );
    assert_eq!(initial, client.snapshot());
    let apply = json!({"subject":subject,"target":{"kind":"existing","entry":entry},
        "draft":{"text":[{"field":"name","change":{"kind":"set","value":"renamed"}}]}});
    assert_eq!(
        client.call("user_apply", apply.clone()).unwrap()["kind"],
        "applied"
    );
    for (command, stale) in [
        ("user_apply", apply),
        ("user_inspect", args),
        ("user_reveal", reveal),
    ] {
        safe(client.call(command, stale).unwrap_err());
    }
    owner.join().unwrap();
}

#[test]
fn user_editor_picked_material_is_bounded_and_dismissal_has_no_side_effect() {
    let home = Home::new();
    let owner = home.owner();
    let client = Client::new(&owner);
    let initial = client.snapshot();
    let files = client.host();
    let context = UserContext::local(&files.context);
    let pick = |kind, paths| tauri::async_runtime::block_on(finish_pick(&context, kind, paths));
    assert_eq!(pick(UserMaterial::Token, None).unwrap(), None);
    let token = home.write("token.txt", JWT);
    assert_eq!(
        pick(UserMaterial::Token, Some(vec![token]))
            .unwrap()
            .as_deref(),
        Some(JWT)
    );
    let excessive = home.write("long.txt", &"x".repeat(64 * 1024 + 1));
    let error = pick(UserMaterial::Token, Some(vec![excessive])).unwrap_err();
    safe(serde_json::to_value(error).unwrap());
    let invalid = home.write("invalid.txt", "not a base64 credential");
    let error = pick(UserMaterial::Key, Some(vec![invalid])).unwrap_err();
    safe(serde_json::to_value(error).unwrap());
    let encoded = home.write("encoded.txt", "YQ\r\n==");
    assert_eq!(
        pick(UserMaterial::Key, Some(vec![encoded]))
            .unwrap()
            .as_deref(),
        Some("YQ\r\n==")
    );
    let pending = "-----BEGIN CERTIFICATE-----\nthis is not valid certificate content\n-----END CERTIFICATE-----\n";
    let certificate = home.write("invalid.pem", pending);
    assert_eq!(
        pick(UserMaterial::Certificate, Some(vec![certificate]))
            .unwrap()
            .as_deref(),
        Some(pending)
    );
    let large_pem = format!(
        "{pending}{}",
        " ".repeat(3 * 1024 * 1024 + 1 - pending.len())
    );
    let oversized = home.write("large.pem", &large_pem);
    let binary = home.path("binary.txt");
    fs::write(&binary, [0xff]).unwrap();
    for (kind, path) in [
        (UserMaterial::Certificate, oversized),
        (UserMaterial::Token, binary),
        (UserMaterial::Key, home.path("")),
    ] {
        let error = pick(kind, Some(vec![path])).unwrap_err();
        safe(serde_json::to_value(error).unwrap());
    }
    assert_eq!(initial, client.snapshot());
    owner.join().unwrap();
}

#[test]
fn user_editor_pending_apply_keeps_the_native_close_review() {
    let _clock_test = CLOCK_TEST.lock().unwrap();
    let home = Home::new();
    home.write("home/.kube/config", &original());
    let owner = start_owner(home.load(CommonArgs::default(), None), 10, paused_clock).unwrap();
    let client = Client::new(&owner);
    let initial = client.subject();
    let entry = client.snapshot()["documents"][0]["entries"]["users"]["rows"][0]["id"].clone();
    let args = json!({"subject":initial,"target":{"kind":"existing","entry":entry},
        "draft":{"text":[{"field":"name","change":{"kind":"set","value":"renamed"}}]}});
    assert_eq!(
        client
            .call("cluster_draft", json!({"active":true}))
            .unwrap(),
        false
    );
    let (waiting, resume) = pause_next_clock();
    let window = client.window.clone();
    let worker = std::thread::spawn(move || invoke(&window, "user_apply", InvokeBody::Json(args)));
    waiting.recv_timeout(WAIT).unwrap();
    client.close();
    assert_eq!(client.subject(), initial);
    safe(
        client
            .call("cluster_close", json!({"discard":true}))
            .unwrap_err(),
    );
    assert!(client.event().is_null());
    resume.send(()).unwrap();
    assert_eq!(worker.join().unwrap().unwrap()["kind"], "applied");
    assert_eq!(
        client
            .call("cluster_draft", json!({"active":false}))
            .unwrap(),
        true
    );
    client
        .call("cluster_close", json!({"discard":true}))
        .unwrap();
    let review = client.wait_event();
    assert_ne!(client.subject(), initial);
    assert_eq!(review["protected"], json!([client.subject()]));
    owner.join().unwrap();
}
