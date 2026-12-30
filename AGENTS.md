# AGENTS.md

kubesmith is a cross-platform kubeconfig editor with a TUI, a Tauri GUI and an embedded web mode. This file holds what an agent cannot learn from the code or the config files. Keep it that way (see Maintenance).

## Working with the owner

- Talk to the owner in Russian. Everything written into the repository is English.
- Treat any outward action as owner-gated: push, creating or changing a remote repository, release, tap, GHCR or Docker Hub. Ask first and wait for a clear yes. A past yes does not cover the next action.
- Work on `main`. Commit small and logical, with Conventional Commits.
- Put no mention of an assistant in commits, PRs, comments, changelog or docs. No `Co-Authored-By`, no "Generated with".

## Agent roles and task flow

Role definitions are maintained by the project tooling. Read the matching TOML file before using or assigning a role. Spawn the named role when it is loaded. For an Orca worker or a delegate without named roles, include the role's developer instructions in the task brief. Read local role files from the main checkout when the task runs in a separate worktree.

- `rust-developer`: all Rust code and Rust unit tests.
- `ui-developer`: the frontend in `gui/`, including the transport layer, tooltips, locales and frontend tests. Uses the approved UI reference.
- `tester`: strict QA. Cannot edit code. Returns `PASS` or `FAIL` with reproduced findings.

The main agent orchestrates, because a subagent does not delegate to another. Run each code task as a loop: developer implements and self-checks, then the tester checks, then bugs go back to the same developer, then the tester checks the whole task again. A task is done only after the tester returns `PASS`. Tasks without code, such as documentation and CI text, are done by the main agent and still checked by the tester when they produce files or commands.

## Parallel work

- Run independent tasks at the same time. Independent means they edit no shared file and need no output of each other.
- Give each parallel task its own git worktree and hand it to a subagent. Use Orca child worktrees for Orca workers and give the tester the worktree that contains the changes.
- The main agent merges the finished worktrees into `main`, resolves conflicts, runs the full checks once more on `main`, and removes the worktrees. Commits stay small and logical.
- Run dependent or file-sharing tasks one after another.

## Source of truth

- Decisions and verified facts are maintained with the project documentation. Contributor workflow is in `CONTRIBUTING.md`.
- Use the project change workflow to propose, approve, apply, verify and archive one change at a time. Start implementation only after the owner approves the proposal.
- Restate the required design inputs in each change plan and keep the implementation aligned with them.

## Language and style

- Supported languages: `en`, `ru`, `es`, `de`, `zh` (Simplified Chinese). This covers the whole application interface (GUI, TUI, web), field help and diagnostics, and the translated documentation. A new user-facing string needs all five languages. English is the source of truth.
- Translated documents are separate files named `<name>.<lang>.md`, for example `README.ru.md`. Translate README and user documentation. Technical specifications and `CONTRIBUTING.md` stay English.
- Code, identifiers, comments, log and error messages are English only.
- Write each comment in ASD-STE100 (Simplified Technical English): short sentences, active voice, one idea per sentence. A comment says what the code at that spot does. History, other modules and plans go to the commit message or a design note.

## Tests

- Write unit tests that call project code and check the result. Do not write guard tests (tests that only check layout, dependency trees, file contents or structure).
- Check structure rules with commands, not tests: `cargo deny` bans for dependency rules (rules in `config/cargo-deny/`), `ldd` for static linking, `zizmor` for workflow rules, `jq` for the Tauri CSP, `rg` for Cyrillic in code.

## Automation

- Local runs use `Taskfile.yml` (go-task). Run `task` to list the tasks and `GH_TOKEN=$(gh auth token) task check` for the checks that CI runs (the workflow lint needs a read token). CI never uses the Taskfile.
- For CI changes, read [What runs when](CONTRIBUTING.md#what-runs-when). Both pipelines limit PR/MR to checks and main to tests. Each service publishes only its own verified stable and prerelease tags. Use Cosign and publish per-file SHA-256 sidecars. Keep each registry's `latest` on its highest verified stable SemVer.
- Assign each job to one event. A change to a check or test command in one CI definition changes the equal command in the other in the same commit. A CI step and a Taskfile task run plain commands, one per line, with explicit parameters. Neither calls a script. When a check needs logic, use the option of a native tool (`cargo deny` bans, `zizmor` audits) instead of a script.
- Run each platform (operating system and architecture) as its own job so that platforms build in parallel. Define the jobs of one kind of work once with a matrix (`strategy.matrix` on GitHub, `parallel: matrix` on GitLab). Do not copy a job per platform and do not loop over platforms inside one job. Builds cover every platform. Unit tests run on Linux amd64 only, because the code is one code base. The Taskfile exposes an explicit release task for every platform and architecture, platform groups, and one all-build task. Every build writes to `dist/<platform>/<architecture>` and names artifacts with their type, such as `kubesmith-tui-linux-amd64` or `kubesmith-gui-macos-arm64`. Every task runs plain commands and no repository script.
- Write no shell aliases and no short invented names for commands. The code must read easily.
- Use explicit release tags with version comments for GitHub Actions and versioned container images. Do not add digest suffixes to version selectors. Prefer maintained GitHub Actions for tool setup and Docker operations, including `setup-node` with `pnpm/action-setup`, `setup-go`, `cosign-installer`, `setup-crane`, `docker/login-action`, `docker/setup-buildx-action` and `docker/build-push-action`. Use a pinned release archive with `curl` and `tar` only when no suitable Action exists. Write tool versions in workflow files. SHA-256 sidecars remain required for release payloads, without blocking workflows on archive hash checks. Runner labels are written in the workflow files.
- Run `rustup toolchain install` once to get the pinned toolchain. Tools that the tasks need and Cargo does not install: `task`, `cargo-deny`, `cargo-audit`, `actionlint`, `zizmor`, `gh`, `check-jsonschema`, `gitlab-ci-local`, `jq`, `jv` (OpenAPI check), Go 1.27.5 or newer for `tools/schemagen`, Node.js 26.14.0 and pnpm 12.31.0 for `gui/` (pnpm refuses another version than `packageManager` in `gui/package.json`; Node 26 ships no Corepack), `wasm-bindgen` 0.2.131 for the browser-only build, and for the cross-build and image tasks `zig`, `cargo-zigbuild` and Docker.

## Facts and dependencies

- Verify every dependency version, upstream API field, runner name and Tauri parameter against its source before use: `cargo search`, crates.io, `npm view`, official docs, `k8s.io/client-go` sources. Record the source and the date in the change record. When a source is unreachable, mark the task blocked.

## Product rules that shape code

- No telemetry and no outgoing network calls. The web mode only listens. Passwordless HTTP is limited to loopback addresses. Wildcard and non-loopback listeners require the configured web password.
- Kubeconfig secrets never reach logs, `Debug` output, panics or crash reports. The web access password may be supplied in the operator settings file, but it never appears in diagnostics, `Debug` output or protocol responses. Mask kubeconfig secrets by default. Fixtures hold fictional values only.
- Forms and TUI commands cannot create an invalid configuration. When an action conflicts with a rule, the UI offers to resolve it and keeps the change undoable. Validation errors appear only for data that came from outside.
- Unknown fields in a kubeconfig survive a save.
- Never edit a version field in a manifest; they stay `0.0.0`. The version comes from `KUBESMITH_VERSION` at build time.

## Layout

Crates live in `crates/` (virtual workspace in the root `Cargo.toml`). `gui/` is excluded from the workspace. `gui/src-tauri` is its own Cargo workspace root (empty `[workspace]` table) with its own `Cargo.lock`. `config/` holds tool rules (`cargo-deny`) and the vendored OpenAPI 3.1 schema files (`config/openapi/`, read by `task schema-lint`).

- `schema/`: `kubeconfig.openapi.yaml` is generated by `tools/schemagen` (its own Go module, pins client-go) from client-go and `schema/overlay.yaml`; never edit it by hand. `task schema-generate` writes it, `task schema-check` fails when it is stale. `schema/i18n/<lang>.yaml` holds the field help (English is the source). A new schema property needs help in all five files.
- `locales/<lang>/<area>.yaml`: the other user-facing core texts, one file per area and language (English is the source), embedded by `kubesmith_core::i18n`. A new area is one entry in its registry plus its five files; `task texts-check` then checks it, together with the field help.

Dependency direction: `kubesmith-core` <- `kubesmith-app` <- (`kubesmith-web`, `gui/src-tauri`, `kubesmith-tui`). `kubesmith-tui` depends on `kubesmith-web`.

When adding shared shell text, use `locales/<lang>/ui.yaml` label/help entries and core named placeholders. Run `task gui-texts-generate` after catalog edits and `task gui-texts-check` to check the committed projection. The GUI dev, build and e2e entrypoints regenerate it from YAML. Use `UiTextProvider` to supply the shell's concrete language and `useUiTexts` for labels and help.

When user-visible behavior changes, update the matching pages and screenshots in `docs/en`, `docs/ru`, `docs/es`, `docs/de` and `docs/zh` in the same change. Run the documentation link and screenshot checks.

Documentation captures are per-language real sessions. `task docs-screenshots` writes one web image per locale. Desktop and terminal captures use the same fictional config and never copy an English image into another locale.

When wiring live hosts, use `WorkspaceOwner` and read `WorkspaceCache` in input/render/GET callbacks. Tauri manages the read context and a local file session. Keep owner stop/join outside callbacks, after the returning app loop or handled build failure. Keep GTK on Tauri's main thread. The macOS application menu and quit Apple event must enter the same close review as the window button. Preserve the AppKit bridge in `gui/src-tauri/src/quit.m` when changing the build or the menu.

When changing terminal sessions or screens, Keep the fixed default palette and layout aligned with screen-06-tui. Keep mode restoration independent after each failure, suppress panic payloads/previous hooks, and join the workspace owner after terminal cleanup. Use the native Shell/Screen cache boundary, current-frame mouse targets and terminal-control sanitization for displayed metadata. Poll timeouts do not promise recovery from native device loss.

When changing appearance themes, use the core 15-scheme catalog and shared settings keys. GUI and web apply the same tokens through shadcn/ui. TUI supports bounded OSC 10/11 discovery, application schemes and embedded schemes with fallback. Keep Termix attribution in NOTICE and test Auto, Truecolor, 256 and 16 color depth behavior.

Keep terminal file operations on the shared command path. Never split literal paths on whitespace or expand shell syntax. Route paste events to explicit input only. Display no YAML payload. Restore bracketed paste independently from mouse capture, raw mode and screen state.

For terminal server forms, poll `ClusterPending` from the input loop. Preserve literal typing and paste in text controls, and check focus and hit targets at 208×56, 80×24 and 65×12.

For terminal user forms, poll `UserPending` and keep a single entity draft with Servers. Review masked rows and explicit JWT or credential selection in the isolated PTY. Follow the current frame for hit targets and the owner projection for committed exec protection.

When implementing workspace read adapters, pass a host-owned `WorkspaceReadContext` to `commands::workspace_snapshot/workspace_changes`. Web startup uses the shared host inputs, owns one Browser owner outside its injected-state router and stops/joins after serving. Keep scope outside request arguments and use the shared malformed-input error helper.

For browser transfers, use the same owner's submission handle and cache. Keep uploads in memory until a reviewed server save. Check the workspace, document ID and revision on the owner. Never give browser commands local file authority. Run `task browser-transfer-test` for focused checks.

Keep the server catalog separate from the open documents. Reuse local folder selection and scan settings. Never take a server path from the browser. Restrict opens to catalog entries and writes to reviewed basenames under a selected folder. Removing a document leaves the disk file intact. Run `task server-storage-test` with fictional data.

For browser-only mode, use the same editor commands and transfer dialogs as the web host. Run the commands in the local WASM workspace. Keep server storage, HTTP requests and shared access warnings out of local file operations. Check full and redacted downloads and encrypted restore with `task browser-only-docker-test`.

Keep the browser transfer routes separate from cached reads. Check the complete request within its size and time limits before dispatch. Run blocking commands off the HTTP loop. Only the download attachment can contain document bytes. Test shared access with two independent browser contexts and fictional files.

Use the browser transport for picker and drop handles. Keep them on the client until the user accepts shared access for that batch. Never retry a transfer automatically. Reserve KUBESMITH_URL for the initial empty workspace and TRANSFER_URL for in-memory transfers. Use a separate temporary home and server per writable Playwright test.

When starting local hosts, use `host::HostInputs` for shared settings capture/load and `LoadedHost::into_owner_start` for desktop owner startup. `PreparedLocal` uses `CommonArgs::source_groups` on the owner worker. Desktop and terminal share path flags, settings search and scan rules.

When building shell rows, use `Workspace::project` and `Document::summary` for names and totals. Keep the producer's tagged identities and row order; render names as inert text and escape terminal controls at the display boundary.

Use the shared shadcn/ui controls in `gui/src/components/ui` and `WorkspaceHelp` for localized shell help. Keep dialog backdrops in CSS for the desktop CSP. Register palette navigation in `workspace-commands.ts` and keep host selection in the transport.

When changing desktop file dialogs, keep one file client per local workspace. Ignore stale completions and recover uncertain replies with a reset and a fresh snapshot. Never retry a write automatically. Compare the Add review with screen 13 at 1024×768 and 1920×1200. Keep the Tauri adapter and SDK behind the conditional import in the transport factory.

For user credentials, use the desktop `user_pick_material` only for an explicitly selected file. Keep picker reads bounded and use the shared entity draft and close gate. Browser reads, edits and explicit disclosure use the typed user routes and the existing transfer admission.

When wiring editor actions, use `Workspace::apply/undo/redo` with the scoped document ID and current revision; keep model/History mutation private. Select an explicit language for workspace action/error messages and use core `validation::message` for diagnostic details.

For Servers, keep one draft in the client. Use `cluster_detail`, `cluster_apply`, `cluster_undo` and `cluster_redo` with the original subject. Never rebase a stale draft or retry a mutation automatically. Run `task cluster-editor-test`.

Load `secrets.env_patterns` from the shared settings for Automatic in exec environment rows. A missing or invalid effective list masks every name. Keep the masked export policy independent.

For user edits, keep row identity in the scoped draft. Keep automatic exec matching and per-row protection separate from displayed text. Review affected fields before removing a protected value. Run `task user-editor-test`.

Use the host-owned `UserContext` for `user_detail`, `user_apply`, `user_preset`, `user_inspect` and `user_reveal`. Reuse document history. Keep draft data and explicit credential results outside publication.

Use the host-owned `ContextEditorContext` and `Transport.contexts` for context details, relationships, name suggestions and mutations. Keep the document ID, revision and original entry positions together. Use the same context form for Linker creation. Reconcile an uncertain mutation through fresh reads and never submit it again.

Use `EntryEditor` to coordinate one graphical draft across Servers and Users. Keep selected JWT files, explicit disclosure and pending imports in the initiating view.

Use the schema keys for server field titles and hints. Keep action text in `ui.yaml`. The same GUI generator exports both sources.

Use `Transport.clusters` for the screen 02 server form. Keep the native CA picker and draft quit guard desktop-only. Resolve drafts before file decisions.

For browser edits, accept only an open upload through the host's cluster context. Keep request bounds and checks aligned with transfers. Check both rendered and original input quotas.

When extending workspace monitoring, use `watch_groups_with_files` for prepared additive groups and retained open paths. A `Rescan` requires discovery and retained-document byte/target verification. Drop the watch on the owner worker because in-flight filesystem IO can delay its join.

When changing watcher queues or eager loading, rerun the release workload `workspace_many_files_burst` and record timings and external peak RSS. `Watcher::statistics` reports local queue counts/flags; it does not keep the backend running or establish a process-memory cap.

For manual file selection, use `OwnerRequest::Admission` to preview before changing sources. Keep paths and content under owner control through the storage choice. Run `task file-actions-test` for focused behavior tests.

Use one `FileActionContext` per local owner. Register native paths with `select`. Keep display strings out of IO. Call `file_submit` once and poll `file_poll` with its exact ticket. After a lost reply use `file_reset` and reconcile from the cache. Never replay a write.

Answer the current scoped lifecycle decision once. Save As follows its new target on success. Redacted file export leaves the editor bound as before. Include clean destinationless documents in exit review.

When wiring storage actions, use `Workspace::save/save_as/save_copy/reload/compare/replace_compared` with scoped IDs and current revisions. Keep comparison handles opaque and preserve completed backup receipts without marking a failed write saved. Workspace persistence uses `files::write_checked` with its inspected target.

When disclosing text or secrets, use explicit `Workspace::export_text/reveal/redacted_comparison` with the scoped document ID and current revision. Redacted comparison uses a valid `ComparisonId` from `compare`; replacement is a separate `replace_compared` action. Obtain reveal addresses through `secret_locations` and keep plaintext accessors out of logs and persisted state.

- `kubesmith-core`: model, IO, schema, validation, i18n, inspectors, discovery, settings, CLI args. No UI, HTTP or webview crates. `kubesmith_core::cli` is the one flag definition of `kubesmith` and `kubesmith-gui`; a new flag goes there. `task completions` and `task man-pages` write English and translated shell completions and man pages from it into `target/<completions|man>/<lang>/` (examples of `kubesmith-core`, nothing ships them yet). CLI descriptions use the shared five-language core catalog. Flag names, value codes, version output and exit codes stay stable.
- `kubesmith-app`: command layer in `kubesmith_app::commands`. Transports map arguments. Generate the TypeScript types with `task bindings` and commit `crates/kubesmith-app/bindings/`. Check freshness with `task bindings-check`. Keep `ts-rs` a dev-dependency and import types with `import type` from `@bindings/*`.
- Register shared commands on both Tauri and HTTP and on the frontend `Transport`. Local file actions belong to the desktop capability and the native terminal only. Keep them out of HTTP and the browser adapter. Use host-owned scope, paths and time.
- `kubesmith-web`: HTTP server for the web mode (axum). It embeds `gui/dist` at build time; a release build without `gui/dist` answers `/` with `503`, and a debug build reads `gui/dist` from disk. `task web-run` builds the frontend and runs `kubesmith --web`; `task web-build` builds the frontend and the release binary. Web and network MCP use the configured HTTP Basic password for wildcard or non-loopback binds.
- `kubesmith-tui`: binary `kubesmith` (TUI by default, web on `--web`, MCP stdio on `--mcp` and MCP Streamable HTTP on `--mcp-listen`). These capabilities may run together and share one owner. `--web-password` resolves before `KUBESMITH_WEB_PASSWORD` and the `web.password` settings value. There is no launcher: `kubesmith-gui` starts on its own. Static musl on Linux.
- Keep HTTP code in `kubesmith-web`. Run `task gui-install` before release builds. Ship one terminal archive and one GUI payload per target. Use ZIP on Windows, DMG for the macOS GUI and tar.gz elsewhere. Run `task release-checksums` after collecting all twelve payloads and their checksums. Use `release-verify-file`, `release-verify-all` and `release-verify-image` with Cosign and crane for downloaded releases. See [Release files](CONTRIBUTING.md#release-files).
- `gui/`: one React frontend for both Tauri and the browser, behind a transport interface. Nothing in `gui/src` may need Tauri at import time. `gui/src-tauri/` builds `kubesmith-gui` (bundle `Kubesmith.app`, identifier `pro.mihalych.kubesmith`). Frontend workspace reads use `Transport.workspaceSnapshot/workspaceChanges` with generated types and explicit calls; shells own polling. `gui-e2e` uses isolated fictional inputs and tests the actual browser Transport against the real loopback server. Frontend commands: `task gui-install`, `gui-lint`, `gui-typecheck`, `gui-e2e` (Playwright against the real `kubesmith --web`; `gui-e2e-browser` installs its browser once), `gui-dev`, `gui-browser-only-build`, `browser-only-test`, `browser-only-docker-build`, `browser-only-docker-test`, `test-gui-frontend`, `test-gui-tauri`, `test-gui-browser`. The browser-only site is static, writes to `dist/browser-only/`, and uses `Dockerfile.browser-only`. Stable release tags also deploy it to `https://mihalych-pro.github.io/kubesmith/`; prerelease tags do not deploy Pages. Release tasks are `build-kubesmith-gui-binary-*` for raw binaries, `build-kubesmith-gui-app-macos-*` for `.app` bundles and `build-kubesmith-gui-dmg-macos-*` for `.dmg` files. Use `hdiutil` without Finder automation. Keep the `Applications` symlink to `/Applications` beside `Kubesmith.app` in local and CI disk images. No task builds a Linux or Windows installer. The canonical branding sources are `gui/public/branding/kubesmith-icon.png` and `gui/public/branding/kubesmith-mark-mono.png`; `task gui-icons-generate` produces the Tauri formats without adding another source copy. shadcn/ui components import `cn` from the `cn` package as the registry generates them; `saveExact` in `gui/pnpm-workspace.yaml` keeps every pin exact.
- `tools/release` is a native Go command for trusted tag jobs. Run `task release-test` with local fixtures. Keep its file order aligned with `release-checksums`. Never use production signing or publication for a local test.
- CI definitions live in `.github/workflows/` and, for GitLab, in `.gitlab-ci.yml` and `.gitlab/`. The upstream is the local GitLab, mirrored to GitHub. Pull requests and merge requests keep their normal checks by default. A request build that has both `ok-to-test` and `ok-to-build` builds all targets and publishes temporary request artifacts only for same-repository requests. Close cleanup removes the temporary artifacts and registry tags.

## Maintenance

- Update this file in the same commit that changes a command, the layout, a convention or a rule above.
- Delete a line when the code, config or `--help` output now shows the same fact.
- Keep the file under 200 lines. Move a topic that only some tasks need into its own document and link it with a clear trigger.
- `CLAUDE.md` imports this file. Do not copy content into it.
