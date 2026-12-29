[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](README.md) · [简体中文](../zh/README.md)

# Desktopanwendung

Die Desktop-App öffnet keinen Serverport. Sie verwendet dieselben [Pfade und Einstellungen](command-line.md) wie das Terminal. Wenn sich das Programm im `PATH` befindet, starte es neben dem [Beispiel](README.md). Verwende unter macOS `/Applications/Kubesmith.app/Contents/MacOS/kubesmith-gui` anstelle des Befehlsnamens.

```sh
kubesmith-gui --file demo.yaml
```

Wähle `demo.yaml` und danach **Server** → `studio`. Ergänze `:6443` an der Server-URL. Wähle **Anwenden** und prüfe die Änderungsmarkierung. Mit **Speichern** wird nur diese Datei geschrieben. **Speichern unter…** wechselt zum neuen Pfad. **Ohne Geheimnisse exportieren** erstellt eine separate maskierte Kopie und lässt die geöffnete Datei unverändert.

Zum manuellen Öffnen einer weiteren Datei wähle **Hinzufügen** → **Datei öffnen**. Wähle das Original, ein Dokument im Speicher oder eine gespeicherte Kopie. **Verknüpfungen** zeigt Beziehungen nur innerhalb der ausgewählten Datei.

![Desktopanwendung](images/desktop-app.png)

## Einstellungseditor

Öffne **Einstellungen**, um Sprache, Darstellung, Quellen, Suchtiefe, Ausschluss- und Sicherungsmuster, Nur-Lesen sowie getrennte Muster für die automatische Maskierung von Exec-Argumenten und Umgebungsvariablen zu ändern. Prüfe die Änderungen zuerst in der Vorschau. **Anwenden** speichert die Einstellungen. **Abbrechen** verwirft den Entwurf. Nach externen Änderungen neu laden. Überschreibungen aus Kommandozeile und Umgebung werden nie gespeichert.

## Darstellungsthemen

System folgt der System- oder Browserpräferenz. Hell und Dunkel verwenden jeweils das ausgewählte Thema. TUI kann dem Anwendungsthema folgen, die Terminalpalette abfragen oder ein eingebautes Thema verwenden. Verfügbare Farbtiefen sind Automatisch, Truecolor, 256 und 16.
