[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](README.md) · [简体中文](../zh/README.md)

# Kubesmith installieren

Wähle für den Alltag einen stabilen Release-Tag und zum Testen einen Vorab-Release-Tag. Öffne [GitHub Releases](https://github.com/mihalych-pro/kubesmith/releases) oder die Releases des GitLab-Projekts. Lade alle Dateien vom selben Anbieter mit demselben Tag herunter. Gibt es noch kein Release, baue die Anwendung wie unten beschrieben selbst.

| System | Terminal und Web | Desktop |
| --- | --- | --- |
| Linux amd64 | `kubesmith-tui-linux-amd64.tar.gz` | `kubesmith-gui-linux-amd64.tar.gz` |
| Linux arm64 | `kubesmith-tui-linux-arm64.tar.gz` | `kubesmith-gui-linux-arm64.tar.gz` |
| macOS amd64 | `kubesmith-tui-macos-amd64.tar.gz` | `kubesmith-gui-macos-amd64.dmg` |
| macOS arm64 | `kubesmith-tui-macos-arm64.tar.gz` | `kubesmith-gui-macos-arm64.dmg` |
| Windows amd64 | `kubesmith-tui-windows-amd64.zip` | `kubesmith-gui-windows-amd64.zip` |
| Windows arm64 | `kubesmith-tui-windows-arm64.zip` | `kubesmith-gui-windows-arm64.zip` |

Wähle `amd64` für Intel oder AMD mit x86-64 und `arm64` für Apple-Chips und andere 64-Bit-ARM-Systeme. Der Webserver ist im Terminalprogramm enthalten. Die Desktop-App läuft separat.

## Vor dem Öffnen prüfen

Verwende eine POSIX-Shell, Cosign 3.1.7 und `sha256sum`. SHA-256 prüft den Dateiinhalt. [Cosign](https://docs.sigstore.dev/cosign/verifying/verify/) prüft, wer ihn signiert hat. Beziehe Tag, Workflow und Aussteller unabhängig von den Dateien.

**GitHub.** Ersetze den Beispiel-Tag durch den genauen Release-Tag einschließlich `v`.

```sh
export TAG="<release-tag>"
export WORKFLOW=https://github.com/mihalych-pro/kubesmith/.github/workflows/tag.yml
export ISSUER=https://token.actions.githubusercontent.com
unset TRUSTED_ROOT
```

**GitLab.** Setze `TAG` auf den gewählten Tag, `ISSUER` auf die bestätigte GitLab-Server-URL und `WORKFLOW` auf die Projekt-URL gefolgt von `//.gitlab-ci.yml` (zwei Schrägstriche). Setze `TRUSTED_ROOT` auf den absoluten Pfad zur JSON-Datei der Sigstore-Vertrauenswurzel, die du separat von der Administration erhältst.

Speichere `F`, `F.sha256`, `F.sigstore.json` und `F.sha256.sigstore.json` im selben Ordner. Öffne dort eine Shell. Setze `FILE` auf den genauen Paketnamen aus der Tabelle.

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

Prüfe, ob `sha256sum` für die gewählte Datei `OK` ausgibt. **Brich ab, wenn eine Datei fehlt oder eine Prüfung fehlschlägt.** Für alle 50 Dateien siehe [Vollständiges Release prüfen](../../CONTRIBUTING.md#release-verification).

Für Container siehe die [Docker-Anleitung](docker.md).

## Anwendung starten

Entpacke das tar.gz- oder ZIP-Archiv. Lege die ausführbare Datei in einem Ordner im `PATH` ab. Starte `kubesmith` im Terminal oder `kubesmith-gui` auf dem Desktop (mit `.exe` unter Windows). Öffne unter macOS das geprüfte DMG und ziehe `Kubesmith.app` auf die Verknüpfung zum Ordner „Programme“ im selben Fenster.

Das Terminalprogramm für Linux ist statisch gelinkt. Die Desktop-App benötigt glibc 2.43 und WebKitGTK 4.1 unter Linux, macOS ab 11 oder Windows 10 ab Version 1803 mit WebView2, einschließlich Windows 11. Weiter zum [ersten Start](README.md).

## Aus dem Quellcode bauen

Installiere die [Entwicklungswerkzeuge](../../CONTRIBUTING.md) und führe diese Befehle im Stammverzeichnis des Repositorys aus.

```sh
task gui-install
task gui-build
task build
```

Starte `./target/debug/kubesmith` oder für den Desktop `task gui-dev`. Lokale Release-Builds liegen unter `dist/<platform>/<architecture>/`. Ihre Prüfsummen belegen keine Herkunft.
