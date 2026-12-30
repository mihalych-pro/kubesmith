[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](README.md) · [简体中文](../zh/README.md)

# Docker

Das Image startet den integrierten Webserver unter Linux auf amd64 und arm64. **Der Server verwendet ein gemeinsames Passwort, wenn es gesetzt ist.** Für lokale Arbeit ohne Passwort veröffentliche Docker nur auf einer Loopback-Adresse. Für eine Wildcard- oder nicht lokale Adresse ist ein Passwort erforderlich, bevor der Listener geöffnet wird. Verwende in diesem Beispiel erfundene Daten.

## Image prüfen

Lege die Vertrauensparameter für Anbieter und Tag gemäß der [Installationsanleitung](install.md) fest. Installiere zusätzlich crane 0.22.1 und `jq`. Verwende für GitHub `ghcr.io/mihalych-pro/kubesmith`. Ersetze diesen Wert für GitLab durch den Pfad aus der Container Registry des Projekts ohne Tag.

Beziehe aus einer unabhängigen vertrauenswürdigen Quelle den vollständigen Digest des OCI-Index einschließlich `sha256:` für `INDEX_DIGEST` und die vollständige Git-Commit-ID des Releases für `SOURCE_COMMIT`. Falls die Registry eine Anmeldung verlangt, melde dich mit Leserechten an.

```sh
export REPOSITORY=ghcr.io/mihalych-pro/kubesmith
(
  set -e
  index="$REPOSITORY@${INDEX_DIGEST:?}"
  manifest=$(crane manifest "$index")
  printf '%s\n' "$manifest" | jq --exit-status '
    (.manifests | map(.platform.os + "/" + .platform.architecture) | sort) == ["linux/amd64", "linux/arm64"]
    and (.manifests | map(.digest) | unique | length) == 2'
  for digest in "$INDEX_DIGEST" $(printf '%s\n' "$manifest" | jq -r '.manifests[].digest'); do
    cosign verify --certificate-identity "${WORKFLOW:?}@refs/tags/${TAG:?}" \
      --certificate-oidc-issuer "${ISSUER:?}" --trusted-root="${TRUSTED_ROOT:-}" \
      --annotations "version=${TAG#v}" --annotations "revision=${SOURCE_COMMIT:?}" \
      "$REPOSITORY@$digest"
  done
)
```

Cosign prüft die Signaturen des Index und beider Plattformmanifeste anhand von Version, Commit und Herausgeber. Brich bei Fehlern ab. Starte das Image mit demselben Digest.

## Lokal starten

Für den ersten Start brauchst du keinen Hostordner. Docker veröffentlicht den Port nur auf der lokalen IPv4-Loopback-Adresse.

```sh
docker run --rm --env KUBESMITH_WEB_PASSWORD=choose-a-local-password -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST"
```

Öffne den [Arbeitsbereich](http://127.0.0.1:8820/) und prüfe, ob der [Status](http://127.0.0.1:8820/healthz) `ok` meldet. Sende dasselbe Passwort über HTTP Basic, zum Beispiel mit `curl --user kubesmith:choose-a-local-password http://127.0.0.1:8820/healthz`. Der Prozess läuft als `65532:65532` und lauscht im Container auf `0.0.0.0:8820`. Beende ihn mit Strg+C. Beim Entfernen des Containers gehen die Daten im Speicher und in seiner beschreibbaren Schicht verloren.

Binde für einen Katalog nur einen eigenen, für diesen Benutzer lesbaren Ordner unter `/home/nonroot/.kube` ein. Auch bei schreibgeschütztem Zugriff bleiben Downloads möglich. Lies vor der Freigabe den Abschnitt [Webmodus](web-mode.md).

## Kubeconfig-Berechtigungen

Der Standardbenutzer des Images ist `65532:65532`. Bei einem nativen Linux-Bind-Mount gehört eine Kubeconfig des Hosts mit Modus `0600` der Host-UID, daher kann der Standardbenutzer des Containers sie nicht lesen. Docker Desktop unter macOS kann das Mount über seine VM abbilden. Das geprüfte arm64-Image konnte die fiktive Datei mit Modus `0600` mit der Standard-UID öffnen. Verwende für ein deterministisches Verhalten mit verschiedenen Docker-Engines ein eigenes schreibgeschütztes Mount außerhalb von `/home/nonroot` mit der UID und GID des Hosts.

```sh
docker run --rm --user "$(id -u):$(id -g)" --env HOME=/tmp --env KUBESMITH_WEB_PASSWORD=choose-a-local-password \
  --volume "$HOME/.kube:/config:ro" \
  -p 127.0.0.1:8820:8820 "$REPOSITORY@$INDEX_DIGEST" \
  --web --dir /config
```

Die Host-Datei bleibt im Modus `0600`, und der Serverkatalog kann sie öffnen. Docker Desktop zeigt für eine numerische UID möglicherweise keinen Benutzernamen an, das ist sicher. Lockere die Kubeconfig-Berechtigungen nicht nur für die Standard-UID.
