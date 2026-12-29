[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](README.md) · [简体中文](../zh/README.md)

# kubesmith

Bearbeite Kubernetes-Verbindungen im Terminal, in der Desktop-App oder im Browser. Wähle eine kubeconfig-Datei, um ihre Server, Benutzer und Kontexte zu bearbeiten. Prüfe die Beziehungen, das YAML und gemeldete Probleme.

[Installation](install.md) · [Terminal](command-line.md) · [Desktop](desktop-app.md) · [Webmodus](web-mode.md) · [Docker](docker.md) · [Nur Browser](browser-only.md)

## Eine erfundene kubeconfig ausprobieren

[Installiere Kubesmith](install.md) und speichere diesen Text als `demo.yaml` in einem leeren Ordner. Es werden keine Zugangsdaten und kein laufender Cluster benötigt.

```yaml
apiVersion: v1
kind: Config
clusters:
- name: studio
  cluster:
    server: https://studio.example.test
users:
- name: alex
  user: {}
contexts:
- name: studio
  context:
    cluster: studio
    user: alex
    namespace: demo
current-context: studio
```

Öffne den Ordner im Terminal. Starte [das Terminalprogramm](command-line.md) oder [die Desktop-App](desktop-app.md) mit `--file demo.yaml`. Wenn weitere Dateien erscheinen, wähle `demo.yaml`. Jede Editor-Registerkarte, einschließlich **Verknüpfungen**, arbeitet nur mit der aktiven Datei.

Wähle unter **Server** `studio` und ergänze `:6443` an der Server-URL. **Anwenden** ändert das Dokument im Speicher. **Abbrechen** verwirft den Entwurf. **Rückgängig** macht eine angewendete Änderung rückgängig. Speichere separat, um die Datei zu schreiben.

**Der Webmodus verwendet ein gemeinsames Passwort, wenn es konfiguriert ist.** Loopback-Adressen wie `127.0.0.1` und `::1` können ohne Passwort laufen. Eine Wildcard- oder Nicht-Loopback-Adresse benötigt ein Passwort, bevor der Listener geöffnet wird. Lies vor dem Start den Abschnitt [öffentlicher Zugriff und Serverordner](web-mode.md).

Um dieselbe Datei im Browser zu testen, folge dem [Webleitfaden](web-mode.md). Du kannst auch einen [Container starten](docker.md), ohne einen Hostordner freizugeben.

![Terminal](images/terminal.png)

![Desktop](images/desktop-app.png)

![Webmodus](images/web-ui.png)
