# Browser-only-Editor

Der Browser-only-Editor verwendet die gemeinsame Kubesmith-Oberfläche und hält kubeconfig-Dokumente und Einstellungen im Browser. Nach dem Laden der Seite verbindet er sich nicht mit einem Kubesmith-Server.

## Offline-Editor bauen und ausliefern

Mit `task gui-browser-only-build` werden Site und `SHA256SUMS` nach `dist/browser-only/` geschrieben. `task browser-only-test` prüft lokalen Transport und Tresor. Das separate unprivilegierte Image wird mit `task browser-only-docker-build` gebaut.

## Browserspeicher

Dokumente bleiben standardmäßig im Speicher. Aktiviere den Browserspeicher nur für dauerhafte Ablage. Der Tresor verschlüsselt Datensätze mit Web Crypto vor der Ablage in IndexedDB. Kennwort und Schlüssel bleiben im Speicher. Ohne das Kennwort können lokale Datensätze nicht entsperrt werden.

## Einstellungen und Export

Verwende Einstellungen importieren und Einstellungen exportieren im dokumentierten YAML- oder TOML-Format. Diese Vorgänge enthalten keine kubeconfig-Bytes. Der Export des aktiven Dokuments startet einen Browser-Download ohne HTTP-Aufruf.

## Statisches Image

Das statische Image liefert nur Dateien aus `dist/browser-only/`. Es enthält keinen Workspace-Server, Dateikatalog oder Server-Speicheraktionen. Nach dem ersten Laden kann das Netzwerk blockiert werden, um den Offline-Betrieb zu prüfen.

## Veröffentlichung und Rollback

Das freigegebene Browser-only-Artefakt liegt in `dist/browser-only/` und enthält `SHA256SUMS`. Geschützte Tags veröffentlichen ein Multiarch-Image in jedem konfigurierten Registry mit dem Tag `browser-only-<version>` und signieren dessen Digest mit Cosign. Stabile Versionen aktualisieren zusätzlich `browser-only-latest`, Vorabversionen behalten nur ihren Versionstag. Das Image enthält kein Rust-Webserver-Binary. Für einen Rollback ersetzen Sie das veröffentlichte Verzeichnis oder Image mit Präfix durch das zuvor geprüfte Artefakt. Der Browser-Tresor bleibt unter demselben Origin gespeichert, deshalb legt ein Rollback der Website diese Daten nicht offen und überschreibt sie nicht.
