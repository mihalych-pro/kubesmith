[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

Kubesmith is a Kubernetes **kubeconfig editor**. Open several files, see which server and user each context selects, fix broken references and export a copy for a teammate. You can edit a file without connecting to a cluster.

[Open the browser editor](https://mihalych-pro.github.io/kubesmith/) · [Download the latest release](https://github.com/mihalych-pro/kubesmith/releases/latest) · [Try a sample file](docs/en/README.md) · [Installation](#installation)

## Choose a mode

| Mode | When to use it | Where your files go |
| --- | --- | --- |
| [Terminal (TUI)](docs/en/command-line.md) | Work from a shell or over SSH. | Files stay on the machine that runs `kubesmith`. |
| [Desktop (GUI)](docs/en/desktop-app.md) | Edit local files in a window with forms and keyboard shortcuts. | `kubesmith-gui` opens files directly and starts no web server. |
| [Web server](docs/en/web-mode.md) · [Docker](docs/en/docker.md) | Share a workspace across browsers. | The server holds uploads in memory. Users can also open server files and save uploads to configured folders. |
| [Browser-only](docs/en/browser-only.md) · [GitHub Pages](https://mihalych-pro.github.io/kubesmith/) | Work privately in a browser or host the static site in Docker. | The browser processes files locally with WebAssembly. You can save an encrypted snapshot in the browser. |

## What you can edit

All tabs work on **the selected file**. Switch files to inspect another configuration. Applying a change updates the document in memory. You can undo or redo edits before you save or download a copy.

- **Servers** — change the Kubernetes API URL, TLS settings, CA certificates and proxy.
- **Users** — configure tokens, client certificates, basic authentication and `exec` plugins. Start with a preset for AWS EKS, GKE, Azure, OIDC, Teleport, DigitalOcean or Deckhouse, or define your own command.
- **Contexts and Linker** — connect a server to a user, set the namespace and current context, and find references before renaming an entry.
- **YAML and Problems** — edit the YAML directly, locate syntax errors, review warnings and apply suggested fixes where available.
- **Credentials** — inspect JWT headers, claims and expiration times without verifying the signature. Choose **Auto**, **Secret** or **Text** for each `exec` argument and environment variable.

**Downloads include secrets by default.** To share a file, choose the option to remove recognized secrets. Review the copy before sending it. The original values stay in the editor.

The interface is available in English, Russian, Spanish, German and Simplified Chinese. Choose light or dark color schemes, follow the system setting or use your terminal palette in the TUI.

## Supported platforms

| Platform | Architectures | TUI with web server and MCP | Desktop GUI |
| --- | --- | --- | --- |
| Linux | amd64, arm64 | Static binary in `.tar.gz` | `.tar.gz` · glibc 2.43 and WebKitGTK 4.1 |
| macOS | Intel, Apple silicon | `.tar.gz` | `.dmg` with Kubesmith.app · macOS 11 or later |
| Windows | amd64, arm64 | `.zip` | `.zip` · Windows 10 version 1803 or later with WebView2 |

Both Docker images support `linux/amd64` and `linux/arm64`. If GitHub Container Registry (GHCR) requires authentication, sign in with read access to the package.

## Installation

Install the terminal editor (`kubesmith`), the desktop app (`kubesmith-gui`) or both. Run the command for each package you want.

[Download and verify a release manually](docs/en/install.md).

### [Homebrew](https://github.com/mihalych-pro/homebrew-tap) · macOS and Linux

```sh
brew install mihalych-pro/tap/kubesmith
brew install --cask mihalych-pro/tap/kubesmith-gui
```

### [Scoop](https://github.com/mihalych-pro/scoop) · Windows

In PowerShell, add the bucket once.

```powershell
scoop bucket add mihalych-pro https://github.com/mihalych-pro/scoop
```

Then install either package or both.

```powershell
scoop install mihalych-pro/kubesmith
scoop install mihalych-pro/kubesmith-gui
```

## Start locally

Run either command from the folder with the [sample `demo.yaml`](docs/en/README.md).

```sh
kubesmith --file demo.yaml
kubesmith-gui --file demo.yaml
```

If several files appear, select `demo.yaml`. Open **Servers** and select `studio` to see its API URL. In the TUI, select the file with the arrow keys, press Tab twice to reach `studio`, then press Enter.

If you install from a macOS disk image, drag Kubesmith.app to Applications. To run the GUI from the shell, use `/Applications/Kubesmith.app/Contents/MacOS/kubesmith-gui`.

The TUI and GUI share settings and file discovery. They combine `~/.kube`, configured sources, `KUBECONFIG` and paths supplied with `--file` or `--dir`. Use `--read-only` to prevent writes to kubeconfig files.

## Run a shared web server

Run `kubesmith --web` and open the address it prints, usually [http://127.0.0.1:8820](http://127.0.0.1:8820). Anyone with access can edit shared documents and download credentials. Check the server account’s `~/.kube` and [configured folders](docs/en/web-mode.md) first. Closing a tab leaves uploaded files on the server.

Only loopback addresses such as `127.0.0.1` and `::1` allow access without a password. For Docker, set and export `KUBESMITH_WEB_PASSWORD` in your shell first. The server listens on all interfaces inside the container. This example publishes the port only on the local machine.

```sh
docker run --rm --publish 127.0.0.1:8820:8820 \
  --env KUBESMITH_WEB_PASSWORD ghcr.io/mihalych-pro/kubesmith:latest
```

Sign in as `kubesmith` with the shared password. See the [Docker guide](docs/en/docker.md) for folder mounts and the [web guide](docs/en/web-mode.md) for TLS and reverse proxy examples.

## Run the browser-only editor

[GitHub Pages](https://mihalych-pro.github.io/kubesmith/) hosts the latest stable release. Prereleases do not update the site. To host the same editor yourself, run the static nginx image and open [http://127.0.0.1:8080](http://127.0.0.1:8080).

```sh
docker run --rm --publish 127.0.0.1:8080:8080 \
  ghcr.io/mihalych-pro/kubesmith:browser-only-latest
```

After the page loads, you can work offline. By default, files stay in memory. Download a copy or save an encrypted snapshot of the open files and settings in IndexedDB before closing the tab. To restore it, use the same site, browser profile and passphrase. See [browser storage and local builds](docs/en/browser-only.md).

From a source checkout, use `task gui-browser-only-build` for the static files in `dist/browser-only/` or `task browser-only-docker-build` for the local image `kubesmith/browser-only:local`.

## Connect an MCP client

Use `kubesmith --mcp` for stdio or `kubesmith --mcp-listen 127.0.0.1:8821` for Streamable HTTP. Combine either with `--web` to share the same workspace. [MCP tools](docs/en/web-mode.md) can read masked YAML, reveal a selected secret and edit documents. Grant access only to trusted clients.

## Screenshots

| Terminal | Desktop |
| --- | --- |
| ![Terminal editor](docs/en/images/terminal.png) | ![Desktop editor](docs/en/images/desktop-app.png) |
| **Shared web workspace** | **Browser-only download options** |
| ![Web workspace](docs/en/images/web-ui.png) | ![Download with or without secrets](docs/en/images/browser-download.png) |

[Contributing](CONTRIBUTING.md) · [Apache License 2.0](LICENSE)
