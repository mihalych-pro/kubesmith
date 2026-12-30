[English](README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Install Kubesmith

Choose a stable release tag for everyday use or a prerelease tag for testing. Look in [GitHub Releases](https://github.com/mihalych-pro/kubesmith/releases) or your project's GitLab Releases. Use one publisher and one tag for all files. If there is no release yet, build from source below.

| System | Terminal + web | Desktop |
| --- | --- | --- |
| Linux amd64 | `kubesmith-tui-linux-amd64.tar.gz` | `kubesmith-gui-linux-amd64.tar.gz` |
| Linux arm64 | `kubesmith-tui-linux-arm64.tar.gz` | `kubesmith-gui-linux-arm64.tar.gz` |
| macOS amd64 | `kubesmith-tui-macos-amd64.tar.gz` | `kubesmith-gui-macos-amd64.dmg` |
| macOS arm64 | `kubesmith-tui-macos-arm64.tar.gz` | `kubesmith-gui-macos-arm64.dmg` |
| Windows amd64 | `kubesmith-tui-windows-amd64.zip` | `kubesmith-gui-windows-amd64.zip` |
| Windows arm64 | `kubesmith-tui-windows-arm64.zip` | `kubesmith-gui-windows-arm64.zip` |

Choose `amd64` for Intel or AMD x86-64 and `arm64` for Apple silicon or other 64-bit ARM systems. The terminal includes the web server. The desktop runs separately.

## Verify before opening

Use a POSIX shell, Cosign 3.1.7 and `sha256sum`. SHA-256 checks the bytes. [Cosign](https://docs.sigstore.dev/cosign/verifying/verify/) checks who signed them. Obtain the expected tag, workflow and issuer independently of the files.

**GitHub.** Replace the example tag with the exact tag you chose, including `v`.

```sh
export TAG="<release-tag>"
export WORKFLOW=https://github.com/mihalych-pro/kubesmith/.github/workflows/tag.yml
export ISSUER=https://token.actions.githubusercontent.com
unset TRUSTED_ROOT
```

**GitLab.** Set `TAG` to your chosen tag, `ISSUER` to the approved GitLab server URL and `WORKFLOW` to the project URL followed by `//.gitlab-ci.yml` (two slashes). Set `TRUSTED_ROOT` to the absolute path of the Sigstore trust root JSON supplied independently by your administrator.

Save `F`, `F.sha256`, `F.sigstore.json` and `F.sha256.sigstore.json` in one folder. Open a shell in that folder. Set `FILE` to the exact package name from the table.

```sh
FILE=kubesmith-tui-linux-amd64.tar.gz
(
  for item in "$FILE" "$FILE.sha256"; do
    cosign verify-blob --bundle "$item.sigstore.json" \
      --certificate-identity "${WORKFLOW:?}@refs/tags/${TAG:?}" \
      --certificate-oidc-issuer "${ISSUER:?}" --trusted-root="${TRUSTED_ROOT:-}" \
      "$item" || exit 1
  done
  sha256sum --check "$FILE.sha256"
)
```

Check that `sha256sum` reports `OK` for the file you selected. **Stop if a file is missing or any check fails.** See [Verify a full release](../../CONTRIBUTING.md#release-verification) for all 50 files.

For containers, follow the [Docker guide](docker.md).

## Open the application

Extract the tar.gz or ZIP. Put the executable on your `PATH`. Run `kubesmith` for the terminal or `kubesmith-gui` for the desktop (add `.exe` on Windows). On macOS open the verified DMG and drag `Kubesmith.app` onto the Applications shortcut in the same window.

The Linux terminal is static. The desktop requires glibc 2.43 and WebKitGTK 4.1 on Linux, macOS 11 or later, or Windows 10 version 1803 or later with WebView2, including Windows 11. Continue with the [first session](README.md).

## Build from source

Install the [development tools](../../CONTRIBUTING.md) and run these commands from the repository root.

```sh
task gui-install
task gui-build
task build
```

Start `./target/debug/kubesmith` or run `task gui-dev` for the desktop. Local release tasks write to `dist/<platform>/<architecture>/`. Their checksums do not certify a publisher.
