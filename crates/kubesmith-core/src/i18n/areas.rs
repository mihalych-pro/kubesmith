//! The registry of text areas.

use crate::inspect::claims;
use crate::validation;

use super::ui;

/// A static description of one text area: its name, its known keys, its field names and the
/// embedded texts of its files.
#[derive(Debug)]
pub(crate) struct Area {
    /// The area name. It is also the file name without `.yaml`.
    pub(crate) name: &'static str,
    /// The entry keys that the area knows.
    pub(crate) keys: &'static [&'static str],
    /// The fields that every entry must have.
    pub(crate) fields: &'static [&'static str],
    /// The texts of `locales/<lang>/<name>.yaml`, in the order of `Language::ALL`.
    pub(crate) texts: [&'static str; 5],
}

/// Every registered area. The completeness check covers each area in this list.
pub(crate) static AREAS: [Area; 6] = [
    Area {
        name: "workspace",
        keys: &[
            "apply",
            "undo",
            "redo",
            "unknown-source",
            "unknown-document",
            "stale-revision",
            "discard-required",
            "unavailable-content",
            "closed",
            "local-files-unavailable",
            "identity-limit",
            "invalid-syntax",
            "operation-refused",
            "new-errors",
            "history-failed",
            "needs-destination",
            "read-only",
            "validation-required",
            "target-in-use",
            "comparison-required",
            "invalid-comparison",
            "read-failed",
            "write-failed",
            "backup-failed",
            "disk-conflict",
            "file-locked",
            "invalid-secret-location",
            "unavailable-secret-location",
            "secret-patterns-invalid",
            "redaction-refused",
            "workspace-read-failed",
            "invalid-workspace-changes",
            "invalid-browser-transfer",
            "browser-transfer-failed",
            "browser-upload-limit",
            "browser-storage-warning",
            "browser-invalid-name",
            "browser-storage-unavailable",
            "browser-storage-failed",
            "browser-not-config",
            "cluster-invalid-input",
            "cluster-busy",
            "cluster-failed",
            "cluster-unavailable",
            "cluster-name-required",
            "cluster-name-duplicate",
            "cluster-ca-limit",
            "cluster-conflict",
            "cluster-server",
            "cluster-proxy",
            "cluster-ca",
            "cluster-required",
            "cluster-invalid",
            "context-invalid-input",
            "context-busy",
            "context-failed",
            "context-unavailable",
            "context-field-required",
            "context-field-duplicate",
            "context-field-invalid",
            "desktop-start-failed",
            "desktop-stop-failed",
            "yaml-invalid-input",
            "yaml-busy",
            "yaml-failed",
        ],
        fields: &["message"],
        texts: [
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/en/workspace.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/ru/workspace.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/es/workspace.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/de/workspace.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/zh/workspace.yaml"
            )),
        ],
    },
    Area {
        name: "tui",
        keys: &[
            "session-failed",
            "shortcut-help",
            "shortcut-quit",
            "shortcut-retry",
            "shortcut-focus",
            "shortcut-list",
            "shortcut-tabs",
            "entry-details-unavailable",
            "help-title",
            "help-focus",
            "help-lists",
            "help-tabs",
            "help-backups",
            "help-mouse",
            "help-close",
            "help-quit",
            "help-retry",
            "compact",
            "exit-question",
            "exit-cancel",
            "exit-discard",
            "shortcut-files",
            "shortcut-save",
            "shortcut-cancel",
            "shortcut-confirm",
            "help-file-actions",
            "help-file-paths",
            "help-file-paste",
            "help-file-save",
            "help-file-prompts",
        ],
        fields: &["message"],
        texts: [
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/en/tui.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/ru/tui.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/es/tui.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/de/tui.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/zh/tui.yaml"
            )),
        ],
    },
    Area {
        name: claims::AREA,
        keys: &claims::KNOWN_CLAIMS,
        fields: &[claims::TITLE_FIELD, claims::DESCRIPTION_FIELD],
        texts: [
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/en/jwt-claims.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/ru/jwt-claims.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/es/jwt-claims.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/de/jwt-claims.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/zh/jwt-claims.yaml"
            )),
        ],
    },
    Area {
        name: validation::AREA,
        keys: &validation::MESSAGE_KEYS,
        fields: &[validation::MESSAGE_FIELD],
        texts: [
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/en/diagnostics.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/ru/diagnostics.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/es/diagnostics.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/de/diagnostics.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/zh/diagnostics.yaml"
            )),
        ],
    },
    Area {
        name: "cli",
        keys: &[
            "about-kubesmith",
            "about-gui",
            "heading-web",
            "heading-mcp",
            "usage-heading",
            "options-heading",
            "help",
            "version",
            "files",
            "dirs",
            "paths",
            "recursive",
            "max-depth",
            "ignore",
            "read-only",
            "lang",
            "theme",
            "config",
            "web",
            "listen",
            "web-password",
            "mcp",
            "mcp-listen",
            "allowed-host",
            "web-password-requires",
            "ignore-invalid",
            "max-depth-invalid",
        ],
        fields: &["message"],
        texts: [
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/en/cli.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/ru/cli.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/es/cli.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/de/cli.yaml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../locales/zh/cli.yaml"
            )),
        ],
    },
    ui::REGISTRATION,
];
