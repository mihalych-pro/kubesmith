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

Use a trusted checkout of this project, a POSIX shell, Go Task (`task`), Cosign 3.1.7, `sha256sum` and `cmp`. Run the commands from the repository root. SHA-256 checks the bytes. [Cosign](https://docs.sigstore.dev/cosign/verifying/verify/) checks who signed them. Obtain the expected tag, workflow and issuer independently of the files.

**GitHub.** Replace the example tag with the exact tag you chose, including `v`.

```sh
export TAG="<release-tag>"
export WORKFLOW=https://github.com/mihalych-pro/kubesmith/.github/workflows/tag.yml
export ISSUER=https://token.actions.githubusercontent.com
unset TRUSTED_ROOT
```

**GitLab.** Set `TAG` to your chosen tag, `ISSUER` to the approved GitLab server URL and `WORKFLOW` to the project URL followed by `//.gitlab-ci.yml` (two slashes). Set `TRUSTED_ROOT` to the absolute path of the Sigstore trust root JSON supplied independently by your administrator.

For a file `F`, put `F`, `F.sha256`, `F.sigstore.json` and `F.sha256.sigstore.json` in one folder. Substitute your folder and filename in this Linux example.

```sh
task release-verify-file DIRECTORY="$HOME/Downloads/single" FILE=kubesmith-tui-linux-amd64.tar.gz
```

Continue only if both signatures and the checksum pass. **Stop if any check fails** or a file is missing. To verify the entire release, see [`task release-verify-all`](../../CONTRIBUTING.md#release-verification).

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
