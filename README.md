[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

Edit Kubernetes connections in a terminal, a desktop window or a browser. Choose a kubeconfig file to work on its servers, users and contexts. Inspect the links between them, review YAML and resolve reported problems.

[Install](docs/en/install.md) · [Terminal](docs/en/command-line.md) · [Desktop](docs/en/desktop-app.md) · [Web mode](docs/en/web-mode.md) · [Docker](docs/en/docker.md)

**Web mode uses one shared password when configured.** Passwordless mode is allowed on loopback addresses such as `127.0.0.1` and `::1`. A wildcard or non-loopback bind requires a password before the listener opens. Review the [public access and server folders](docs/en/web-mode.md) before starting.

[Try a fictional kubeconfig](docs/en/README.md)

## Browser-only editor

Build the offline browser editor with `task gui-browser-only-build`. It writes the static site to `dist/browser-only/`. Documents stay in memory unless you explicitly enable the encrypted browser vault. Build the separate static image with `task browser-only-docker-build`.

Use the [published browser-only editor](https://mihalych-pro.github.io/kubesmith/) for the latest stable release. Each stable release updates this GitHub Pages site. It runs in the browser and does not use a Kubesmith server.

![Terminal](docs/en/images/terminal.png)

![Desktop](docs/en/images/desktop-app.png)

![Web mode](docs/en/images/web-ui.png)

[Browser-only editor](docs/en/browser-only.md)
