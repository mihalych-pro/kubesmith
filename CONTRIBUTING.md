# Contributing to kubesmith

kubesmith is licensed under Apache-2.0 (see `LICENSE`). Project decisions and verified facts are recorded in the user and contributor documentation.

## Language

- Write code, identifiers, comments, log and error messages and commit messages in English.
- Translate only the application locales and the user documentation. A translation is a separate file named `<name>.<lang>.md`, for example `README.ru.md` and `README.zh.md`. The languages are `en`, `ru`, `es`, `de` and `zh` (Simplified Chinese). English is the source of truth.
- A user-visible behavior change updates the matching pages and screenshots in `docs/en`, `docs/ru`, `docs/es`, `docs/de` and `docs/zh` in the same change. Run the documentation link and screenshot checks.

## Comments

Write comments in the ASD-STE100 (Simplified Technical English) style. A comment says what the code at that spot does. Use short sentences, active voice and one idea per sentence. Do not write history, plans or notes about other modules.

```rust
// Good: return the first path that exists.
// Bad: we used to scan all paths here, but this changed later, see the other module.
```

## Tests

- Write unit tests that call project code and check the result or the error.
- Do not write guard tests (tests that only check layout, dependency trees, file contents or structure).
- Check structure rules with CI commands, not with tests.

## Commits

- Use Conventional Commits. Keep commits small and logical.
- Do not mention an assistant in a commit, PR, comment or document. Do not add `Co-Authored-By` or "Generated with" lines.
- Do not commit secrets. Fixtures and examples hold fictional values only. Documentation names CI secrets and never shows values.

## Versions

Keep `Cargo.toml`, `gui/src-tauri/Cargo.toml` and `gui/package.json` at `0.0.0`. Local build tasks set `KUBESMITH_VERSION` to `0.0.0-dev-<commit>`. A plain `cargo build` defaults to `0.0.0-dev`. Invalid SemVer stops the build. Release builds take the tag without its leading `v`. See [What runs when](#what-runs-when) for the release rules.

## Facts and dependencies

Verify a dependency version, an upstream API field, a runner name or a platform parameter against its source before use. Use `cargo search`, crates.io, `npm view`, the official docs or the upstream source. Record the source, version and date in the change description.

## Development workflow

Keep each change focused. Run the relevant checks before committing. Review the complete diff, update user documentation for visible behavior changes and keep generated files synchronized with their sources.

## Local setup and checks

- Install `rustup`. Run `rustup toolchain install` in the repository. It installs the pinned toolchain from `rust-toolchain.toml`.
- Install [Task](https://taskfile.dev) (`task`). Run `task` to list the tasks. Run `task check` for the checks that CI runs on Rust code.
- The tasks need these tools: `cargo-deny`, `cargo-audit`, `actionlint`, `zizmor`, the GitHub CLI `gh` (for the token of `zizmor`), for the GitLab pipeline `check-jsonschema` and `gitlab-ci-local`, Go 1.27.5 or newer for the schema generator and `jv` for the OpenAPI check (`task lint`). The musl tasks need `zig`, `cargo-zigbuild` and Docker. The explicit versions of the CI tools are in the workflow files. Container images and GitHub Actions use release tags without digest suffixes. Take other platforms from the release page of each tool. Keep SHA-256 checks for downloaded archives and release payloads.
- Schema: `schema/kubeconfig.openapi.yaml` comes from `tools/schemagen`. To move to a new client-go release, run `go -C tools/schemagen get k8s.io/client-go@vX.Y.Z`, then `task schema-generate`. If the generator names an overlay path, fix `schema/overlay.yaml` (a field was removed or renamed). Then add the help of new fields to the five files in `schema/i18n/`; `task texts-check` lists what is missing. Commit `go.mod`, `go.sum`, the schema and the help together.
- For `gui/`: Node.js 26 (the Active LTS line) and pnpm 12.31.0, the version in `packageManager` of `gui/package.json`. Node 26 ships no Corepack, so install pnpm yourself (pnpm.io/installation). Then run `task gui-install`. `task gui-dev` starts the desktop app with live reload. `task test-gui-frontend`, `task test-gui-tauri` and `task test-gui-browser` run the GUI tests separately. The `build-kubesmith-gui-binary-*` tasks build raw GUI binaries for one platform and architecture. The `build-kubesmith-gui-app-macos-*` tasks build `.app` bundles and the `build-kubesmith-gui-dmg-macos-*` tasks build compressed `.dmg` files containing the app with `hdiutil`, separately for macOS arm64 and Intel. This avoids Finder automation and works from a terminal or CI runner. The aggregate GUI tasks are `build-kubesmith-gui-binaries`, `build-kubesmith-gui-macos` and `build-kubesmith-gui-all`. These release tasks produce unsigned local artifacts. No task builds a Linux or Windows installer. On Linux the Tauri build needs the WebKitGTK packages from the Tauri prerequisites page (v2.tauri.app/start/prerequisites).
- The canonical GUI branding sources are `gui/public/branding/kubesmith-icon.png` and `gui/public/branding/kubesmith-mark-mono.png`. Run `task gui-icons-generate` after changing either source. It regenerates the Tauri icon formats, using the color source for PNG/ICO assets and the monochrome source for the macOS ICNS asset.
- Shared shell text comes from `locales/<lang>/ui.yaml`. Run `task gui-texts-generate` after editing it and commit `gui/src/generated/ui-texts.json` with the YAML. `task texts-check` checks the catalogs and their named placeholders. `task gui-texts-check` exports to `target/gui-ui-texts-check.json` and compares its bytes with the committed resource without rewriting the source resource.
- Browser-only mode uses the shared frontend with local WASM editing and an encrypted IndexedDB vault. Run `task gui-browser-only-build`, `task browser-only-test` and `task browser-only-docker-test`. The static output is `dist/browser-only/` and the separate image uses `Dockerfile.browser-only`; browser-only mode has no server catalog or host filesystem authority.
- `task gui-build` builds the frontend. `pnpm --dir gui dev` and `pnpm --dir gui build` regenerate the UI texts before starting Vite, including when Tauri calls them from its dev and build hooks. `pnpm --dir gui e2e` builds the frontend before starting Playwright. While the dev server is running, run `task gui-texts-generate` after a YAML edit to reload the new texts.
- Web mode: `task web-run` builds the frontend and runs `kubesmith --web` on `127.0.0.1:8820` (a free port when 8820 is busy); pass flags after `--`, for example `task web-run -- --listen 127.0.0.1:9000` or `task web-run -- --listen 0.0.0.0:8820`. `task web-build` builds the frontend and the release binary with the frontend embedded. The server accepts only `localhost`, names under `.localhost` and IP addresses in the `Host` header; add a LAN name with `--allowed-host NAME` (repeatable), for example `task web-run -- --listen 0.0.0.0:8820 --allowed-host kube.lan`. A Rust build without `gui/dist` works, and the binary then answers `/` with `503` and the build hint. `task gui-e2e` runs the Playwright tests against the real `kubesmith --web` on a free port; run `task gui-e2e-browser` once before, it downloads Chrome Headless Shell (about 100 MiB) into the Playwright cache.
- Browser host isolation: from the repository root, run `pnpm --dir gui e2e browser-host-isolation.spec.ts` for the focused acceptance case. The Playwright server uses a temporary copy of `gui/e2e/fixtures` as its home, takes configured file and folder sources from `browser-host-settings.toml`, sets `KUBECONFIG` to a separate fictional file, and passes its copy of `mounted` with `--dir` on loopback. The shell reads actual snapshot and changes responses from a workspace with no open documents. The separate server catalog is available even in read-only mode.
- Command line: both applications take their flags from `kubesmith_core::cli`. `task completions` writes bash, elvish, fish, PowerShell and zsh completions for both applications into `target/completions/<lang>` for `en`, `ru`, `es`, `de` and `zh`. `task man-pages` writes both man pages into `target/man/<lang>`. Check the generated shell files with `bash -n` and `zsh -n`, and check every man page with `mandoc -T lint`. The explicit `--lang` selects translated help and application-owned parse messages. Without it, early output is English. Flag names, value codes, version output and exit codes stay stable.
- CLI integration tests copy the binary into a temporary directory and set `HOME`, XDG, platform config variables, `KUBESMITH_SYSTEM_CONFIG_DIR` and `KUBESMITH_CONFIG` to temporary fictional paths. This prevents files in `/etc/kubesmith` or beside the repository binary from changing test output. Production uses `/etc/kubesmith` unless `KUBESMITH_SYSTEM_CONFIG_DIR` overrides the system settings folder.
- Minimum supported GUI versions: macOS 11.0, Windows 10 version 1803 with the WebView2 runtime (or Windows 11), Linux with glibc 2.43 and WebKitGTK 4.1 (Ubuntu 26.04 LTS and newer; install `libwebkit2gtk-4.1-0` to run the raw binary).

### Shared browser files

Use `kubesmith --web` only with trusted clients. Anyone who can reach the server can open listed server files, download originals with credentials and remove shared documents for everyone. With writes enabled, any client can save uploads to disk and confirm replacement of an existing kubeconfig. The server has no login. Leave it on loopback unless you intend to share access. A workspace ID identifies a running instance and grants no privacy.

**Before upgrading**, review the server account and its settings. Web mode now shares the existing `~/.kube` of that account by default. It adds `sources.folders` from the common settings, then `-d/--dir` arguments and positional directories in command-line order. The first directory wins for aliases. Supplying `--dir` keeps the default folder. The same depth, ignore and backup patterns apply as in the local apps. Individual `sources.files`, `KUBECONFIG` entries and positional files do not add folders. Web mode rejects `--file`.

Use an isolated account or container with a dedicated volume. For memory-only operation use an account without a `.kube` directory and no configured or command-line folders. The server skips absent folders. With `--read-only`, clients can still open and download server files. Use **Open from server** for a listed kubeconfig or backup. Refresh the list after changes on disk. A catalog entry becomes a shared document only when someone opens it.

Open **Add → Open file** or drop files into the window. Check the selection and confirm sharing before upload. The browser sends one file at a time. The server keeps up to 32 files in memory, at most 5 MiB each and 32 MiB of input in total. Closing a tab leaves them available. **Remove from shared workspace** asks for confirmation and removes the selected upload for all clients. Stopping the server clears all uploads. Removal and shutdown leave server files and backups intact.

In **Servers**, typing changes only the local draft. **Cancel** drops it. **Apply** changes the shared document in memory, including references when renaming a unique server. Anyone with access can edit or undo the latest change, even one made by another client. A stale revision cannot overwrite a newer one. Reload the current entry before editing it again. The server checks the size of the current rendered documents as well as the original input, with the same 5 MiB and 32 MiB limits.

The **Users** form uses the same shared history and draft rules. Applying a user edit can make its credentials available to other clients. The JWT inspector marks the signature as unverified. It shows claim values after a separate disclosure action in the requesting view. Selecting a standalone token file for inspection reads it in that view. It stays outside the shared document.

**Download** offers a full copy of the latest applied revision or a copy with recognized secrets replaced. Check the result before sharing it. URL query strings and fragments can still contain sensitive data. Removing secrets from the download leaves the shared original available. The `--read-only` flag prevents disk writes and still allows in-memory edits and downloads. Editing an open server file never changes the disk copy. Download the edited file before removing it or stopping the server. An existing server binding cannot be saved again through **Save to server**.

Uploads default to memory. On a writable server choose a folder and filename during upload or use **Save to server** later. Even when you choose memory, another client can save the shared document. Review a proposed free name or explicitly confirm replacement with a backup. Check each outcome in a batch. A failed save leaves an admitted upload in memory. Only recognized kubeconfigs can be saved on the server. Use a single filename of at most 231 UTF-8 bytes. The destination volume must support hard links for new files. Manage disk space and backup retention separately from the open document limits. A catalog scan stops with an error above 8,192 entries or 128 MiB of input.

| Browser request | Body | Result |
| --- | --- | --- |
| `POST /api/workspace/upload` | Multipart form with JSON `metadata` including consent and one `file` named `upload.bin` | Document ID |
| `POST /api/workspace/download` | JSON with the document ID, revision, filename, mode and optional validation acknowledgement | Attachment or JSON validation review |
| `POST /api/workspace/remove` | JSON with the document ID, revision and confirmation for everyone | Removed document ID |
| `GET /api/workspace/storage` | None | Shared folder labels, file and backup entries, document bindings and write policy |
| `POST /api/workspace/storage/open` | Workspace and catalog file IDs and shared consent | Open document ID |
| `POST /api/workspace/storage/review` | Document ID, revision, folder ID and filename | Review ID, optional free name and validation error count |
| `POST /api/workspace/storage/save` | Document ID, revision, review ID, replacement decision and `acknowledgedErrors` (error count or `null`) | Saved document ID |
| `POST /api/workspace/cluster/detail` | Document subject and current cluster entry ID | Field states, diagnostics, CA summary and usage |
| `POST /api/workspace/cluster/apply` | Document subject, new or existing target, field changes and optional confirmation | Fresh entry ID, required review or field refusal |
| `POST /api/workspace/cluster/undo` | Document subject | Current revision and history availability |
| `POST /api/workspace/cluster/redo` | Document subject | Current revision and history availability |
| `POST /api/workspace/user/detail` | Document subject and current user entry ID | Masked field states, usage and diagnostics |
| `POST /api/workspace/user/apply` | Document subject, target, typed draft and optional confirmation | Fresh entry ID, required review or refusal |
| `POST /api/workspace/user/preset` | Document subject, target and typed preset inputs | Masked preview |
| `GET /api/workspace/user/presets` | None | Static preset descriptors |
| `POST /api/workspace/user/inspect` | Document subject, user entry ID and typed inspection | Selected certificate, key-pair or JWT information |
| `POST /api/workspace/user/reveal` | Document subject, user entry ID and typed secret selector | One value for explicit disclosure |

A subject contains a workspace-scoped document ID and an exact decimal revision string. Use the generated types in `crates/kubesmith-app/bindings`. Keep detail and history requests within 8 KiB and Apply within 8 MiB of JSON. A certificate import accepts up to 3 MiB of PEM after decoding. User detail, inspection and reveal also use the 8 KiB limit. User Apply and preset preview use 8 MiB. A selected client certificate and key together use at most 3 MiB decoded. Credential paths are fields in the document.

If a transfer loses its response, check the latest workspace snapshot and catalog before deciding what to do. Never replay a POST automatically.

Run `task browser-transfer-test`, `task server-storage-test`, `task cluster-editor-test` and `task user-editor-test` for file, workspace and editor behavior. Run `task gui-e2e` to exercise transfers and edits in separate browser contexts with fictional data. Keep the tests independent of the order of the other browser tests.

### Schema generator

The committed kubeconfig schema is generated from the pinned `k8s.io/client-go` module and `schema/overlay.yaml`. Run `task schema-test`, `task schema-check`, `task schema-lint` and `task schema-help-check` before changing the schema. `task schema-drift` reports the pinned version and changed schema paths without writing the committed file. Edit missing help entries in all five catalogs before committing a schema change.

The scheduled schema workflow keeps the drift report as an artifact. It does not update the schema or help catalogs automatically. Accepting client-go drift requires regenerating the schema, reviewing the overlay and adding all five help translations.

### Rules for automation

- `Taskfile.yml` is for local runs only. CI does not use it.
- A CI step and a Taskfile task run plain commands with explicit parameters. They do not call scripts. Use the option of a native tool when a check needs logic.
- Do not write shell aliases or short invented names for commands. Short command-line flags such as `-p` are fine.

### Dependency rules

Run `task dependency-rules` to check the Cargo graphs. The core rule in `config/cargo-deny/core.toml` excludes UI, HTTP, runtime and webview crates across targets and dependency kinds. The terminal binary always links the HTTP server. The task checks for `axum` and runs `task no-gui-rule TARGET=<target>` for each musl target in parallel.

### Release files

Run `task gui-install` first. Every TUI release task builds the frontend before compiling the terminal binary. Start `kubesmith` for the terminal or `kubesmith --web` for the embedded server. Neither requires a desktop webview. Start `kubesmith-gui` separately.

| Platform | TUI | GUI | Architecture labels |
| --- | --- | --- | --- |
| Linux | tar.gz | tar.gz | amd64, arm64 |
| macOS | tar.gz | DMG containing `Kubesmith.app` and an `Applications` symlink to `/Applications` | amd64, arm64 |
| Windows | ZIP | ZIP | amd64, arm64 |

The release path is `dist/<platform>/<architecture>/kubesmith-<tui|gui>-<platform>-<architecture>.<extension>`. Each archive contains one executable at its root, named `kubesmith` or `kubesmith-gui` with an additional `.exe` on Windows. Raw binaries, local app bundles and Docker saves stay local. Keep version fields in manifests at `0.0.0`. Local tasks embed the Git-based development version described above.

- Run `task build-kubesmith-tui-linux-amd64` for one static Linux binary. Linux and macOS TUI tasks use Zig. Use `macos-intel` in task names for macOS amd64. The terminal groups are `build-kubesmith-linux`, `build-kubesmith-macos`, `build-kubesmith-windows` and `build-kubesmith-all`. Run `task musl-verify-all` to check both static binaries in Ubuntu containers.
- Use `task build-kubesmith-gui-binary-linux-arm64` or the matching platform task with the native GUI toolchain. On macOS, use `task build-kubesmith-gui-macos` for the binaries and disk images. Windows builds require the MSVC toolchain and libarchive tar with ZIP support. Run tasks with a POSIX command environment and `sha256sum`.
- `task build-all-release` requests every target and requires all toolchains. On separate hosts, run the matching tasks at the same revision and version, collect the twelve files and their `.sha256` files under the matching `dist` subdirectories and run `task release-checksums`. This checks all twelve before writing `dist/SHA256SUMS`. Use [Release verification](#release-verification) for signed downloads.
- `task image ARCH=arm64` verifies and extracts the corresponding Linux TUI archive before building the local image. See [Local container checks](#local-container-checks).

### Release verification

Use Cosign 3.1.7 for all three tasks. Image verification also needs crane 0.22.1 and jq. Work from a trusted checkout. Get the issuer, workflow URL, exact tag, source revision and expected image digest independently of the files you verify. A checksum alone cannot identify the publisher.

For GitHub, set the expected tag and workflow in your shell. Use the workflow that signed the release.

```sh
export TAG="<release-tag>"
export WORKFLOW=https://github.com/mihalych-pro/kubesmith/.github/workflows/tag.yml
export ISSUER=https://token.actions.githubusercontent.com
```

For self-managed GitLab use the approved issuer URL and the full project URL followed by `//.gitlab-ci.yml` for `WORKFLOW`. Keep both slashes. Set `TRUSTED_ROOT` to an absolute path to the independently provisioned Sigstore trusted root JSON. Do not copy trust settings from the download. The tasks check the exact certificate identity `WORKFLOW@refs/tags/TAG`.

For a single payload, put the file, its checksum and both Cosign bundles in one directory. The task verifies both signatures and compares the checksum with the exact basename and contents. For a full release, use a separate flat directory with exactly the 50 project files. Leave out generated source links. The task verifies all 25 signatures and matches the signed manifest byte for byte to the twelve checksums in release order.

```sh
task release-verify-file DIRECTORY="$HOME/Downloads/single" FILE=kubesmith-tui-linux-amd64.tar.gz
task release-verify-all DIRECTORY="$HOME/Downloads/full"
```

For an image, supply the registry repository without a tag, the full index digest including `sha256:` and the full source commit ID. The task checks the signed version and revision annotations on the index and on each of the two distinct Linux manifests. It reads the registry by digest and does not change any tags.

```sh
task release-verify-image REPOSITORY=ghcr.io/mihalych-pro/kubesmith DIGEST="$INDEX_DIGEST" REVISION="$SOURCE_COMMIT"
```

### What runs when

A valid tag starts six builds in each service. Only protected tags with the signing configuration below can proceed to staging and publication.

| Event | GitHub | GitLab |
| --- | --- | --- |
| Pull or merge request | Code checks; request builds only with both `ok-to-test` and `ok-to-build` | Code checks; request builds only with both `ok-to-test` and `ok-to-build` |
| Push to `main` | Rust, frontend and release-tool tests on Linux amd64 | Rust, frontend and release-tool tests on Linux amd64 |
| Stable release tag | GitHub Release and GHCR image | GitLab Release and project registry image |
| Prerelease release tag | GitHub prerelease and versioned image | Release labeled as a prerelease and versioned image |

Only SemVer tags with a leading `v` and no build metadata start distribution builds. Each service builds and verifies its own files. Attach files to GitHub Releases. The server image keeps its existing tags. The browser-only image uses the `browser-only-<version>` prefix and `browser-only-latest` in GitHub Container Registry and GitLab Container Registry. On GitLab, link files from the Generic Package Registry to the release and publish images to `$CI_REGISTRY_IMAGE`. Neither pipeline depends on the other. Request builds are separate from releases and are enabled only by both request labels. Homebrew, Scoop and AUR work belongs in separate repositories.

When a pull request or merge request has both `ok-to-test` and `ok-to-build`, the request path builds all six binary target pairs and the server and browser-only OCI images. GitHub uses `pr-<number>` and GitLab uses `mr-<iid>` for the temporary image tags and artifact names. The product version remains valid SemVer `0.0.0-pr.<number>` or `0.0.0-mr.<iid>`. The browser-only tag adds the `browser-only-` prefix. Fork requests may run the build but never receive registry write permissions or publish images. Closing or merging the request removes the temporary artifacts and image tags. Request builds do not sign, publish to Docker Hub, update `latest` or create a release. GitLab uses an environment stop job for close cleanup, with seven-day expiry as a fallback.

Use the exact source commit (`GITHUB_SHA` or `CI_COMMIT_SHA`) and pass the tag without `v` as `KUBESMITH_VERSION`. Use the same version for Tauri and the OCI version label. Bind the release to this revision and to the verified OCI index digest and both Linux manifest digests. The twelve payloads in [Release files](#release-files) and their verification data make exactly 50 files.

For each payload `F`, include `F.sha256`, `F.sigstore.json` and `F.sha256.sigstore.json`. Use basenames in checksums so downloads work in one directory. Also provide `SHA256SUMS` and `SHA256SUMS.sigstore.json`. Verify all Cosign bundles and the signed OCI index and platform digests against the expected signing identity and tag before release. Missing or invalid signatures block that publisher. Restrict signing and write grants to trusted release jobs.

Versioned images use the tag without `v`. Serialize stable promotion per registry. Recheck the highest verified, published stable SemVer before assigning `latest` to its index digest. A later `1.9.1` release cannot displace `2.0.0`. Prereleases and failed checks leave `latest` untouched. External actions require the owner's explicit permission each time.

### Release configuration and recovery

Run `task release-test` to exercise the publisher with local fixtures. The native command in `tools/release` is a separate Go module. It uses Cosign 3.1.7 and crane 0.22.1. The application does not include these tools.

- **GitHub.** Protect release tags in `mihalych-pro/kubesmith`. Only trusted image jobs request OIDC tokens. The expected issuer is `https://token.actions.githubusercontent.com`. Verification requires the exact tag workflow identity and commit. Package writes publish server images with their named version tags and browser-only images with the `browser-only-` prefix. Cosign signs the resulting index and platform digests. The request workflow grants package writes only to same-repository requests after both labels are present. Docker Hub publication is disabled by default. Enable the repository variable `KUBESMITH_DOCKERHUB_ENABLED=true` only when ready, then add protected `DOCKERHUB_USERNAME` and `DOCKERHUB_TOKEN` secrets. Only the publisher can create the release draft and upload assets.
- **GitLab.** Set `KUBESMITH_BUILD_TAG_PREFIX` to change the default `kubesmith` routing prefix. The build jobs use `<prefix>-<linux|macos|windows>-<amd64|arm64>`. Linux uses Docker, macOS uses Bash and Windows uses PowerShell. The image jobs use `<prefix>-oci-<amd64|arm64>` with Bash and Docker Buildx. Browser-only tags use the `browser-only-` prefix in `$CI_REGISTRY_IMAGE`. Labeled merge requests use `mr-<iid>` artifact names and tags, and the review environment stop job removes them on close or merge. For self-managed signing, independently verify the Sigstore deployment. Configure protected variables `KUBESMITH_SIGNING_ISSUER` (server URL) and `KUBESMITH_SIGNING_PROJECT` (full project URL), and protected file variables `TRUSTED_ROOT` and `SIGNING_CONFIG`. Use the root CI configuration path `.gitlab-ci.yml`. Only after confirming trust, set the protected variable `KUBESMITH_SIGNING_ENABLED=true`. Leave it unset to keep all release registry writes and publication disabled. Only signing jobs request an ID token with audience `sigstore`.

Preserve the tag, source revision, OCI index digest and signed artifact together. Each OCI signature binds the version, revision, checksum manifest digest and the digest of all 50 files. Keep the generated release title and description intact. They identify the verified result for retries and stable promotion.

After a partial upload, retry only the failed publication job within the seven-day signed artifact retention period. It verifies both sides again, reuses matching bytes and fills missing draft assets or package files. A conflict stops the job. Do not regenerate signatures, overwrite files or retag an existing version. Inspect the stored and expected digests before taking any corrective action. A missing signature, unresolved identity, incomplete file set or failed lookup blocks promotion. If only promotion failed, retry that job. It reads all release pages under the registry lock and rechecks the winning release and its image. An existing `latest` with no matching release requires manual review.

To suspend distribution, disable the GitHub tag workflow or unset the GitLab signing switch in the affected service. Remove either request label to stop request builds. Obtain permission before each remote change.

### Local container checks

`task image ARCH=<amd64|arm64>` and `task image-all` build the local image from `dist/` with the `Dockerfile`. Run the image with `docker run --rm -p 127.0.0.1:8820:8820 kubesmith:local-arm64` and open `http://127.0.0.1:8820`. The image runs as user 65532 and listens on all interfaces inside the container. Publish only on loopback as shown. The workspace starts with no open documents. Mount a dedicated directory at `/home/nonroot/.kube` or pass `--dir` for another mount. On a native Linux bind mount, a host kubeconfig with mode `0600` is owned by the host UID and is not readable by 65532. Docker Desktop on macOS may map the mount through its VM; the checked arm64 image could open the fictional mode-0600 file with the default UID. Keep the file mode and use the host UID/GID for deterministic behavior across Docker engines, for example `docker run --rm --user "$(id -u):$(id -g)" --env HOME=/tmp \
  --volume "$HOME/.kube:/config:ro" \
  -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST" \
  --web --dir /config`. Another command replaces the default, for example `docker run --rm kubesmith:local-arm64 --version`. The image has no Docker `HEALTHCHECK` (no shell in the base); orchestrators probe `GET /healthz`.

### GitLab pipeline

The pipeline starts in `.gitlab-ci.yml` and lives in `.gitlab/ci/`. `task gitlab-lint` checks the files against the GitLab schema with `check-jsonschema` and lists the jobs with `gitlab-ci-local`. `task gitlab-run JOB=<job>` runs one job in Docker on amd64 with `gitlab-ci-local`. `task gitlab-run-no-gui-rule TARGET=<target>` runs one entry of the matrix job `no-gui-rule`. `gitlab-ci-local` reads only files that git tracks, so `git add` new pipeline files first. See [What runs when](#what-runs-when) for the event rules.

### Workflow checks

`task workflows-lint` runs `actionlint` (syntax) and `zizmor --pedantic` (version comments, permissions, concurrency and other security audits). The unpinned-actions rule is disabled because this project uses explicit release tags instead of digest selectors. `zizmor` needs a read token for its online audits, so run `GH_TOKEN=$(gh auth token) task workflows-lint` (or `task check`). The checks of the version comments do not run in `--offline` mode.

## Pushing

Do not push or publish anything without the owner's explicit permission.

### Documentation screenshots

`task docs-screenshots` builds the frontend and terminal web binary and writes the deterministic browser screenshot to each `docs/<lang>/images/web-ui.png`. The desktop image is captured from the built application on macOS after `task build-kubesmith-gui-app-macos-arm64`.

```sh
task build-kubesmith-gui-app-macos-arm64
capture_root=$(mktemp -d)
for language in en ru es de zh; do
  mkdir -p "$capture_root/$language/.kube"
  printf '%s\n' 'apiVersion: v1' 'kind: Config' 'clusters:' '- name: studio' '  cluster:' '    server: https://studio.example.test' 'users:' '- name: alex' '  user: {}' 'contexts:' '- name: studio' '  context:' '    cluster: studio' '    user: alex' 'current-context: studio' > "$capture_root/$language/.kube/config"
  HOME="$capture_root/$language" KUBECONFIG="$capture_root/$language/.kube/config" \
    dist/macos/arm64/kubesmith-gui-macos-arm64.app/Contents/MacOS/kubesmith-gui --lang "$language" &
  app_pid=$!
  sleep 4
  osascript <<'APPLESCRIPT'
tell application "System Events"
  tell process "kubesmith-gui"
    set frontmost to true
    set position of window 1 to {0, 0}
    set size of window 1 to {1280, 720}
  end tell
end tell
APPLESCRIPT
  window_id=$(swift - <<'SWIFT'
import CoreGraphics
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
for window in windows {
  if window[kCGWindowOwnerName as String] as? String == "Kubesmith",
     let id = window[kCGWindowNumber as String] {
    print(id)
    break
  }
}
SWIFT
  )
  raw_capture="$capture_root/$language/desktop-app-retina.png"
  window_capture="$capture_root/$language/desktop-app-window.png"
  screencapture -x -l "$window_id" "$raw_capture"
  sips --cropToHeightWidth 1440 2560 --cropOffset 76 112 "$raw_capture" --out "$window_capture" >/dev/null
  sips --resampleHeightWidth 720 1280 "$window_capture" --out "docs/$language/images/desktop-app.png" >/dev/null
  kill "$app_pid"
  wait "$app_pid" || true
done
rm -rf "$capture_root"
```

The resize uses the configured 1280x720 logical points. Capture that window
directly with `screencapture -l`, remove only the macOS window shadow from the
Retina frame, then resample the application frame to the same 1280x720
dimensions used by the documentation. Do not crop an older image.

Capture the terminal image from a real PTY at 208x56 with the same fictional file. Select
the embedded scheme and terminal theme source in the Settings screen before each run.
Use the resulting frame as `docs/<lang>/images/terminal.png`; keep the five language
sessions separate.

### Browser-only editor

`task gui-browser-only-build` builds the shared React shell with the local WASM model and writes the static site to `dist/browser-only/`. The build does not start the Kubesmith web server. The browser-only transport runs the workspace commands in WebAssembly. Reuse the web forms, validation and download review. Keep server folders and shared access controls out of the static build. Documents stay in memory by default. **Save locally** encrypts a snapshot of the open documents and applied settings in IndexedDB. **Unlock** restores documents only into an empty workspace. `task browser-only-test` runs the local transport, vault and settings tests. `task browser-only-docker-build` builds `Dockerfile.browser-only`, which serves only the static directory. Protected version tags publish the multi-architecture image with `browser-only-<version>` to each configured registry. Stable tags also update `browser-only-latest`.
