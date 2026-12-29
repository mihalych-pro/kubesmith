package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestHelpReportIsCompleteForRepositoryCatalogs(t *testing.T) {
	report, missing, err := helpReport("../../schema/kubeconfig.openapi.yaml", "../../schema/i18n")
	if err != nil {
		t.Fatal(err)
	}
	if len(missing) != 0 {
		t.Fatalf("missing = %v", missing)
	}
	if !strings.Contains(report, "paths: 60") {
		t.Fatalf("report = %q", report)
	}
}

func TestHelpReportNamesMissingLanguage(t *testing.T) {
	dir := t.TempDir()
	for _, language := range helpLanguages {
		data, err := os.ReadFile(filepath.Join("../../schema/i18n", language+".yaml"))
		if err != nil {
			t.Fatal(err)
		}
		if language == "de" {
			lines := strings.SplitAfter(string(data), "\n")
			start := 0
			for i, line := range lines {
				if strings.HasPrefix(line, "Config.kind:") {
					start = i
					break
				}
			}
			end := start + 1
			for end < len(lines) && (lines[end] == "\n" || strings.HasPrefix(lines[end], " ") || strings.HasPrefix(lines[end], "#")) {
				end++
			}
			data = []byte(strings.Join(append(lines[:start], lines[end:]...), ""))
		}
		if err := os.WriteFile(filepath.Join(dir, language+".yaml"), data, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	_, missing, err := helpReport("../../schema/kubeconfig.openapi.yaml", dir)
	if err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(missing["Config.kind"], ","); got != "de" {
		t.Fatalf("missing Config.kind = %q", got)
	}
}

func TestChangedSchemaPathsAreSortedAndNamed(t *testing.T) {
	oldData := []byte("components:\n  schemas:\n    Config:\n      properties:\n        kind: {type: string}\n        users: {type: array}\n")
	newData := []byte("components:\n  schemas:\n    Config:\n      properties:\n        apiVersion: {type: string}\n        kind: {type: integer}\n")
	paths, err := changedSchemaPaths(oldData, newData)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"components.schemas.Config.properties.apiVersion", "components.schemas.Config.properties.kind.type", "components.schemas.Config.properties.users"}
	if strings.Join(paths, "\n") != strings.Join(want, "\n") {
		t.Fatalf("paths = %v, want %v", paths, want)
	}
}
