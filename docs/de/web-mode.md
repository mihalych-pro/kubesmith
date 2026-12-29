[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](README.md) · [简体中文](../zh/README.md)

# Webmodus

Der Webmodus verwendet ein gemeinsames Passwort, wenn es gesetzt ist. Ein Start ohne Passwort ist auf jeder Loopback-Adresse erlaubt, einschließlich `127.0.0.1` und `::1`. Für eine Wildcard- oder nicht lokale Adresse ist ein Passwort erforderlich, bevor der Listener geöffnet wird. Alle authentifizierten Clients teilen den Workspace und können geeignete Serverdateien einschließlich Zugangsdaten öffnen und herunterladen.

Verwende für einen reinen Speichertest ein eigenes Konto mit leerem Home-Verzeichnis und ohne konfigurierte Quellen oder [Docker](docker.md) ohne Mounts. Der Katalog enthält das vorhandene `~/.kube` des Serverkontos, `sources.folders`, `--dir` und Positionsordner. Das Hinzufügen eines Ordners behält die Standardquellen bei. `KUBECONFIG` und einzelne Dateien füllen den Katalog nicht.

```sh
kubesmith --web
```

Öffne die ausgegebene Adresse, normalerweise `http://127.0.0.1:8820`. Der Standardwert kann auf einen freien Port ausweichen. Mit `--listen 127.0.0.1:9000` legst du Adresse und Port fest. `--allowed-host` erlaubt einen zusätzlichen Hostnamen. Prüfe `/healthz` auf `ok`. Antwortet die Oberfläche in einem lokalen Build mit 503, baue das Frontend vor dem erneuten Server-Build.

![Weboberfläche](images/web-ui.png)

## Passwort und öffentlicher Zugriff

Wähle eine Passwortquelle. Ein nicht leeres `--web-password` hat Vorrang vor `KUBESMITH_WEB_PASSWORD`, diese Variable vor `web.password` in der ausgewählten Einstellungsdatei. Leere Werte werden ignoriert. Der HTTP-Basic-Benutzer ist `kubesmith`. Für Dienste empfiehlt sich eine Umgebungsvariable oder eine geschützte Einstellungsdatei.

```sh
KUBESMITH_WEB_PASSWORD='fictional-web-pass' kubesmith --web --listen 127.0.0.1:8820
KUBESMITH_WEB_PASSWORD='fictional-web-pass' kubesmith --web --listen 0.0.0.0:8820 --allowed-host editor.example.test
```

TLS, Reverse-Proxy-Routing und die öffentliche Host/Origin-Policy liegen beim Proxy. Die Anwendung behält ihre vorhandenen Anfrageprüfungen.

### nginx

```nginx
server {
    listen 443 ssl;
    server_name editor.example.test;

    location / {
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_pass http://127.0.0.1:8820;
    }
}
```

### Traefik

```yaml
http:
  routers:
    kubesmith:
      rule: Host(`editor.example.test`)
      entryPoints: [websecure]
      service: kubesmith
      tls: {}
  services:
    kubesmith:
      loadBalancer:
        passHostHeader: true
        servers:
          - url: http://127.0.0.1:8820
```

### Caddy

```caddyfile
editor.example.test {
    reverse_proxy 127.0.0.1:8820 {
        header_up Host {host}
        header_up X-Forwarded-Proto {scheme}
    }
}
```

## Teilen, herunterladen und entfernen

Ziehe [demo.yaml](README.md) in das Fenster, prüfe die Warnung und wähle **Im Speicher behalten** und **Hochladen**. Angewendete Änderungen sehen alle. Lade einen veralteten Entwurf neu, bevor du es erneut versuchst. **Herunterladen** speichert eine Browserkopie des aktuellen Dokuments. **Geheimnisse entfernen (zum Teilen)** maskiert erkannte Secrets nur in dieser Kopie. Prüfe sie vor dem Teilen.

Mit einem beschreibbaren Ordner kann jeder Client für einen Upload **Auf Server speichern…** wählen. Prüfe Ziel und möglichen Ersatz. Änderungen an einer bereits gebundenen Serverdatei ändern den Datenträger nicht. `--read-only` erlaubt weiterhin Downloads und Änderungen im Speicher. Beim Schließen des Tabs bleibt das Dokument im Speicher. Bestätige **Aus dem gemeinsamen Arbeitsbereich entfernen**, um es für alle zu entfernen. Bereits auf dem Datenträger gespeicherte Dateien bleiben erhalten.

## Eingebettetes MCP

Das Terminalprogramm kann lokalen Agenten denselben Arbeitsbereich bereitstellen. `--mcp` aktiviert den stdio-Transport. `--mcp-listen` aktiviert einen getrennten Streamable-HTTP-Endpunkt auf `127.0.0.1:8821`. Die Optionen sind unabhängig und können zusammen mit `--web` laufen. Alle aktivierten Transporte teilen sich einen Workspace-Besitzer. Mit `--mcp-listen 127.0.0.1:9900` wird eine andere Adresse gewählt. Bei `--web --listen 0.0.0.0:8820 --mcp-listen` übernimmt MCP die Web-IP und behält seinen eigenen Port.

Stdio-MCP benötigt keine HTTP-Zugangsdaten. Netzwerk-MCP verwendet dasselbe Passwort wie der Webmodus. Ein Loopback-Listener kann ohne Passwort laufen, ein Wildcard- oder nicht lokaler Listener wird ohne gesetztes Passwort nicht geöffnet. Jeder authentifizierte Client erhält die Schreibrechte des startenden Benutzers. Die Werkzeuge listen offene Dokumente, lesen maskiertes YAML, geben einen ausdrücklich ausgewählten Geheimniswert frei, erstellen oder ersetzen Dokumente und bearbeiten **Server**, **Benutzer** und **Kontexte** mit Revisionsprüfung. Verwende beim Testen fiktive Dateien. Geschützte Werte bleiben maskiert, bis reveal ausdrücklich einen Wert auswählt.

```sh
kubesmith --mcp --file ./fictional.yaml
kubesmith --web --mcp --mcp-listen 127.0.0.1:8821
```

## Darstellungsthemen

Web verwendet denselben Katalog und dieselben Darstellungseinstellungen wie die Desktop-Anwendung. Der Systemmodus folgt der Farbvorgabe des Browsers. Das Thema wird lokal angewendet und erzeugt keine Netzwerkanfrage.
