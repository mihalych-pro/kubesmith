# Browser-only-Editor

Der Browser-only-Editor verwendet die gemeinsame Kubesmith-Oberfläche und hält kubeconfig-Dokumente und Einstellungen im Browser. Nach dem Laden der Seite verbindet er sich nicht mit einem Kubesmith-Server.

## Offline-Editor bauen und ausliefern

Mit `task gui-browser-only-build` werden Site und `SHA256SUMS` nach `dist/browser-only/` geschrieben. `task browser-only-test` prüft lokalen Transport und Tresor. Das separate unprivilegierte Image wird mit `task browser-only-docker-build` gebaut.

## Dateien öffnen und bearbeiten

Wähle **Hinzufügen → Datei öffnen** oder ziehe eine oder mehrere Dateien in den Editor. Prüfe und bestätige die Liste. Wähle eine Datei, um ihre Server, Benutzer, Kontexte oder den YAML-Text zu bearbeiten. **Verknüpfungen** zeigt die Beziehungen in dieser Datei. Unter **Probleme** findest du Fehler und Warnungen. Du kannst übernommene Änderungen rückgängig machen und wiederholen. Die Originaldatei auf dem Datenträger bleibt unverändert.

## Browserspeicher

Standardmäßig bleiben Dokumente im Arbeitsspeicher. Gib unter **Einstellungen** eine Passphrase ein und wähle **Lokal speichern**. Kubesmith verschlüsselt alle offenen Dateien und die übernommenen Einstellungen mit Web Crypto und speichert eine Momentaufnahme in IndexedDB. Bestätige beim nächsten Speichern, dass du diese Momentaufnahme ersetzen möchtest. Der Bearbeitungsverlauf und noch nicht übernommene Änderungen sind nicht enthalten.

Öffne zum Wiederherstellen einen leeren Arbeitsbereich auf derselben Website im selben Browserprofil. Gib die Passphrase ein und wähle **Entsperren**. Ohne die Passphrase kannst du die Momentaufnahme nicht wiederherstellen. **Sperren** löscht den Schlüssel aus dem Speicher. Offene Dateien bleiben sichtbar, bis du sie entfernst oder den Tab schließt. **Lokale Daten löschen** entfernt die gespeicherte Momentaufnahme.

## Einstellungen und Download

**Einstellungen importieren** liest die Einstellungen des Browser-Editors aus einer YAML- oder TOML-Datei. **Einstellungen exportieren** lädt die übernommenen Einstellungen einschließlich der Schriftart und Schriftgröße als YAML-Datei herunter. Sie enthält keine kubeconfig-Daten.

Wähle **Herunterladen**, gib den Dateinamen ein und prüfe das Validierungsergebnis. Standardmäßig enthält die Kopie auch Geheimnisse wie Tokens, Passwörter und private Schlüssel. Wähle zum Weitergeben **Geheimnisse entfernen (zum Teilen)**. Prüfe die Kopie vor der Weitergabe auf weitere vertrauliche Daten. Die Werte im offenen Dokument bleiben erhalten.

![Downloadoptionen für die aktive Datei](images/browser-download.png)

## Statisches Image

Das statische Image liefert nur Dateien aus `dist/browser-only/`. Es enthält keinen Workspace-Server, Dateikatalog oder Server-Speicheraktionen. Nach dem ersten Laden kann das Netzwerk blockiert werden, um den Offline-Betrieb zu prüfen.

## Veröffentlichung und Rollback

Das freigegebene Browser-only-Artefakt liegt in `dist/browser-only/` und enthält `SHA256SUMS`. Geschützte Tags veröffentlichen ein Multiarch-Image in jedem konfigurierten Registry mit dem Tag `browser-only-<version>` und signieren dessen Digest mit Cosign. Stabile Versionen aktualisieren zusätzlich `browser-only-latest`, Vorabversionen behalten nur ihren Versionstag. Das Image enthält kein Rust-Webserver-Binary. Für einen Rollback ersetzen Sie das veröffentlichte Verzeichnis oder Image mit Präfix durch das zuvor geprüfte Artefakt. Der Browser-Tresor bleibt unter demselben Origin gespeichert, deshalb legt ein Rollback der Website diese Daten nicht offen und überschreibt sie nicht.
