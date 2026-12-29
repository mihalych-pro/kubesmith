[English](../en/README.md) · [Русский](../ru/README.md) · [Español](../es/README.md) · [Deutsch](../de/README.md) · [简体中文](../zh/README.md)

# Kommandozeile

Starte den Terminaleditor in dem Ordner, der [das Beispiel](README.md) enthält.

```sh
kubesmith --help
kubesmith --version
kubesmith --file demo.yaml
```

Wähle `demo.yaml` mit ↑ oder ↓. Drücke Tab, um **Server** zu erreichen, noch einmal Tab für `studio` und danach Enter. Wechsle mit Tab zur Server-URL und ergänze `:6443`. F4 übernimmt den Entwurf. Die Änderungsmarkierung erscheint, während die Datei auf dem Datenträger unverändert bleibt. Ctrl+S schreibt die ausgewählte Datei. Mit q auf dem Hauptbildschirm beendest du das Programm.

Mit `,` öffnest du die Einstellungen. Die ausgewählte Zeile bleibt beim Bewegen mit ↑ und ↓ sichtbar. Ein schmales Terminal zeigt weniger Tastenkürzel. Verlasse die Einstellungen mit Esc und öffne die Hilfe mit F1 oder ?. Mit PageDown kannst du sie scrollen.

![Terminal](images/terminal.png)

## Quellen und Optionen

Terminal und Desktop verwenden dieselben Einstellungen und dieselbe Suche. Beim Start werden `~/.kube`, konfigurierte Dateien und Ordner, `KUBECONFIG` sowie Kommandozeilenpfade zusammengeführt. Wiederhole `-f/--file` und `-d/--dir`, um Quellen hinzuzufügen. Positionspfade sind ebenfalls möglich. Ein Ordner erhält die Standardquellen.

Mit `--recursive` gibt es keine Tiefenbegrenzung, mit `--max-depth 1` werden nur direkte Kinder durchsucht. Wiederhole `--ignore GLOB`, um Namen auszuschließen. `--read-only` verhindert das Schreiben von kubeconfig-Dateien auf den Datenträger, erlaubt aber Änderungen im Speicher.

`--config FILE` hat Vorrang vor `KUBESMITH_CONFIG`. Wähle die Sprache mit `--lang en|ru|es|de|zh` und das Thema mit `--theme system|light|dark`. Build-Versionen kommen aus `KUBESMITH_VERSION`.

`--web-password PASSWORD` setzt das gemeinsame HTTP-Basic-Passwort. Das Flag hat Vorrang vor `KUBESMITH_WEB_PASSWORD` und `web.password` in der ausgewählten Einstellungsdatei. Listener ohne Passwort sind nur auf Loopback-Adressen erlaubt.

`kubesmith --web` startet den [Server](web-mode.md) statt des Terminaleditors. `--file` wird abgelehnt und einzelne Dateieingaben werden ignoriert.
