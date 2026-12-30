[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

Bearbeite Kubernetes-Verbindungen im Terminal, in der Desktop-App oder im Browser. Wähle eine kubeconfig-Datei, um ihre Server, Benutzer und Kontexte zu bearbeiten. Prüfe die Beziehungen, das YAML und gemeldete Probleme.

[Installation](docs/de/install.md) · [Terminal](docs/de/command-line.md) · [Desktop](docs/de/desktop-app.md) · [Webmodus](docs/de/web-mode.md) · [Docker](docs/de/docker.md)

**Der Webmodus verwendet ein gemeinsames Passwort, wenn es gesetzt ist.** Loopback-Adressen wie `127.0.0.1` und `::1` können ohne Passwort verwendet werden. Für eine Wildcard- oder nicht lokale Adresse ist ein Passwort erforderlich, bevor der Listener geöffnet wird. Lies vor dem Start die [öffentlichen Zugriffshinweise und Serverordner](docs/de/web-mode.md).

[Eine erfundene kubeconfig ausprobieren](docs/de/README.md)

## Browser-only-Editor

Baue den Editor ohne Server mit `task gui-browser-only-build`. Die statische Site wird nach `dist/browser-only/` geschrieben. Dokumente bleiben im Speicher, bis du den verschlüsselten Browser-Tresor ausdrücklich aktivierst. Das separate statische Image wird mit `task browser-only-docker-build` gebaut.

Nutze den [veröffentlichten Browser-only-Editor](https://mihalych-pro.github.io/kubesmith/) des neuesten stabilen Releases. Jedes stabile Release aktualisiert diese GitHub-Pages-Site. Der Editor läuft im Browser und verwendet keinen Kubesmith-Server.

![Terminal](docs/de/images/terminal.png)

![Desktop](docs/de/images/desktop-app.png)

![Webmodus](docs/de/images/web-ui.png)

[Browser-only-Editor](docs/de/browser-only.md)
