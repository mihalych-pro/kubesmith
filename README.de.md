[English](README.md) · [Русский](README.ru.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [简体中文](README.zh.md)

# <img src="gui/public/branding/kubesmith-icon.png" width="40" alt=""> kubesmith

Kubesmith ist ein **Editor für kubeconfig-Dateien** von Kubernetes. Öffne mehrere Dateien, prüfe, welchen Server und welchen Benutzer ein Kontext verwendet, korrigiere fehlerhafte Verweise und exportiere eine Kopie für dein Team. Zum Bearbeiten brauchst du keine Verbindung zu einem Cluster.

[Editor im Browser öffnen](https://mihalych-pro.github.io/kubesmith/) · [Aktuelles Release herunterladen](https://github.com/mihalych-pro/kubesmith/releases/latest) · [Beispieldatei ausprobieren](docs/de/README.md) · [Installation](#installation)

## Welcher Modus passt zu dir?

| Modus | Einsatz | Speicherort |
| --- | --- | --- |
| [Terminal (TUI)](docs/de/command-line.md) | Arbeite in der Shell oder über SSH. | Die Dateien bleiben auf dem Rechner, auf dem `kubesmith` läuft. |
| [Desktop (GUI)](docs/de/desktop-app.md) | Bearbeite lokale Dateien in einem Fenster mit Formularen und Tastenkürzeln. | `kubesmith-gui` öffnet Dateien direkt und startet keinen Webserver. |
| [Webserver](docs/de/web-mode.md) · [Docker](docs/de/docker.md) | Nutze einen gemeinsamen Arbeitsbereich in mehreren Browsern. | Der Server hält hochgeladene Dateien im Arbeitsspeicher. Nutzer können auch Serverdateien öffnen und hochgeladene Dateien in den konfigurierten Ordnern speichern. |
| [Nur im Browser](docs/de/browser-only.md) · [GitHub Pages](https://mihalych-pro.github.io/kubesmith/) | Arbeite für dich im Browser oder stelle die statische Website mit Docker bereit. | Der Browser verarbeitet die Dateien lokal mit WebAssembly. Du kannst einen verschlüsselten Stand im Browser speichern. |

## Funktionen

Alle Registerkarten beziehen sich auf **die ausgewählte Datei**. Wechsle die Datei, um eine andere Konfiguration zu prüfen. Übernommene Änderungen bleiben zunächst im Arbeitsspeicher. Du kannst sie rückgängig machen und wiederholen, bevor du die Datei speicherst oder eine Kopie herunterlädst.

- **Server** — ändere die URL der Kubernetes-API, TLS-Einstellungen, CA-Zertifikate und den Proxy.
- **Benutzer** — konfiguriere Token, Clientzertifikate, HTTP-Basisauthentifizierung und `exec`-Plugins. Wähle eine Vorlage für AWS EKS, GKE, Azure, OIDC, Teleport, DigitalOcean oder Deckhouse oder gib einen eigenen Befehl ein.
- **Kontexte und Verknüpfungen** — ordne einem Server einen Benutzer zu, lege den Namespace und den aktuellen Kontext fest und prüfe vor dem Umbenennen, wo ein Eintrag verwendet wird.
- **YAML und Probleme** — bearbeite YAML direkt, finde Syntaxfehler, prüfe Warnungen und übernimm verfügbare Korrekturvorschläge.
- **Zugangsdaten** — sieh dir JWT-Header, Claims und Ablaufzeiten an. Die Signatur wird dabei nicht geprüft. Wähle für jedes Argument und jede Umgebungsvariable eines `exec`-Plugins **Automatisch**, **Geheim** oder **Text**.

**Downloads enthalten standardmäßig auch geheime Daten.** Wähle vor der Weitergabe die Option zum Entfernen erkannter Geheimnisse. Prüfe die Kopie vor dem Versand. Die ursprünglichen Werte bleiben im Editor erhalten.

Die Oberfläche ist auf Deutsch, Englisch, Russisch, Spanisch und in vereinfachtem Chinesisch verfügbar. Wähle ein helles oder dunkles Farbschema, übernimm die Systemeinstellung oder verwende in der TUI die Farbpalette des Terminals.

## Unterstützte Plattformen

| Plattform | Architekturen | TUI mit Webserver und MCP | Desktop-GUI |
| --- | --- | --- | --- |
| Linux | amd64, arm64 | Statisch gelinkte Programmdatei in `.tar.gz` | `.tar.gz` · glibc 2.43 und WebKitGTK 4.1 |
| macOS | Intel, Apple silicon | `.tar.gz` | `.dmg` mit Kubesmith.app · ab macOS 11 |
| Windows | amd64, arm64 | `.zip` | `.zip` · ab Windows 10 Version 1803 mit WebView2 |

Beide Docker-Images unterstützen `linux/amd64` und `linux/arm64`. Falls die GitHub Container Registry (GHCR) eine Anmeldung verlangt, melde dich mit Leserechten für das Paket an.

## Installation

Du kannst den Terminaleditor (`kubesmith`), die Desktop-App (`kubesmith-gui`) oder beide installieren. Führe für jedes gewünschte Paket den passenden Befehl aus.

[Release manuell herunterladen und prüfen](docs/de/install.md).

### [Homebrew](https://github.com/mihalych-pro/homebrew-tap) · macOS und Linux

```sh
brew install mihalych-pro/tap/kubesmith
brew install --cask mihalych-pro/tap/kubesmith-gui
```

### [Scoop](https://github.com/mihalych-pro/scoop) · Windows

Füge den Bucket einmalig in PowerShell hinzu.

```powershell
scoop bucket add mihalych-pro https://github.com/mihalych-pro/scoop
```

Installiere anschließend eines der Pakete oder beide.

```powershell
scoop install mihalych-pro/kubesmith
scoop install mihalych-pro/kubesmith-gui
```

## Lokal starten

Führe einen der beiden Befehle im Ordner mit der [Beispieldatei `demo.yaml`](docs/de/README.md) aus.

```sh
kubesmith --file demo.yaml
kubesmith-gui --file demo.yaml
```

Wenn mehrere Dateien angezeigt werden, wähle `demo.yaml`. Öffne unter **Server** den Eintrag `studio`, um die API-URL zu sehen. Wähle in der TUI die Datei mit den Pfeiltasten aus, drücke zweimal die Tabulatortaste, um zu `studio` zu gelangen, und drücke dann die Eingabetaste.

Wenn du unter macOS die DMG-Datei verwendest, ziehe Kubesmith.app in den Ordner „Programme“. Starte die GUI aus der Shell mit `/Applications/Kubesmith.app/Contents/MacOS/kubesmith-gui`.

TUI und GUI verwenden dieselben Einstellungen und Suchregeln. Beide berücksichtigen `~/.kube`, konfigurierte Quellen, `KUBECONFIG` und die mit `--file` oder `--dir` angegebenen Pfade. Mit `--read-only` verhinderst du Schreibzugriffe auf kubeconfig-Dateien.

## Gemeinsamen Webserver starten

Starte `kubesmith --web` und öffne die angezeigte Adresse, normalerweise [http://127.0.0.1:8820](http://127.0.0.1:8820). Alle mit Zugriff können gemeinsame Dokumente bearbeiten und Zugangsdaten herunterladen. Prüfe zuerst `~/.kube` des Serverkontos und die [konfigurierten Ordner](docs/de/web-mode.md). Hochgeladene Dateien bleiben nach dem Schließen des Tabs auf dem Server.

Nur Loopback-Adressen wie `127.0.0.1` und `::1` erlauben den Zugriff ohne Passwort. Setze und exportiere für Docker zuerst die Variable `KUBESMITH_WEB_PASSWORD` in deiner Shell. Im Container lauscht der Server auf allen Schnittstellen. Dieses Beispiel gibt den Port nur auf dem lokalen Rechner frei.

```sh
docker run --rm --publish 127.0.0.1:8820:8820 \
  --env KUBESMITH_WEB_PASSWORD ghcr.io/mihalych-pro/kubesmith:latest
```

Melde dich als `kubesmith` mit dem gemeinsamen Passwort an. Die [Docker-Anleitung](docs/de/docker.md) erklärt das Einbinden von Ordnern. Die [Web-Anleitung](docs/de/web-mode.md) enthält Beispiele für TLS und Reverse-Proxys.

## Editor nur im Browser ausführen

Auf [GitHub Pages](https://mihalych-pro.github.io/kubesmith/) läuft die aktuelle stabile Version. Vorabversionen ändern die Website nicht. Um den Editor selbst zu hosten, starte das nginx-Image mit der statischen Website und öffne [http://127.0.0.1:8080](http://127.0.0.1:8080).

```sh
docker run --rm --publish 127.0.0.1:8080:8080 \
  ghcr.io/mihalych-pro/kubesmith:browser-only-latest
```

Sobald die Seite geladen ist, kannst du offline arbeiten. Dateien liegen zunächst nur im Arbeitsspeicher. Lade vor dem Schließen des Tabs eine Kopie herunter oder speichere die offenen Dateien und Einstellungen verschlüsselt in IndexedDB. Verwende zur Wiederherstellung dieselbe Website, dasselbe Browserprofil und dieselbe Passphrase. Weitere Informationen findest du unter [Browserspeicher und lokale Builds](docs/de/browser-only.md).

Im Quellverzeichnis erzeugt `task gui-browser-only-build` die statischen Dateien in `dist/browser-only/`. Mit `task browser-only-docker-build` erstellst du das lokale Image `kubesmith/browser-only:local`.

## MCP-Client verbinden

Verwende `kubesmith --mcp` für stdio oder `kubesmith --mcp-listen 127.0.0.1:8821` für Streamable HTTP. Mit `--web` nutzt du denselben Arbeitsbereich im Browser. [MCP-Werkzeuge](docs/de/web-mode.md) können YAML mit maskierten Geheimnissen lesen, einzelne geheime Werte anzeigen und Dokumente bearbeiten. Gewähre nur vertrauenswürdigen Clients Zugriff.

## Bildschirmfotos

| Terminal | Desktop |
| --- | --- |
| ![Terminaleditor](docs/de/images/terminal.png) | ![Desktop-Editor](docs/de/images/desktop-app.png) |
| **Gemeinsamer Arbeitsbereich im Web** | **Downloadoptionen im Browser** |
| ![Webmodus](docs/de/images/web-ui.png) | ![Download mit oder ohne geheime Daten](docs/de/images/browser-download.png) |

[Mitwirken](CONTRIBUTING.md) · [Apache-Lizenz 2.0](LICENSE)
