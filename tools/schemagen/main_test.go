package main

import (
	"bytes"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestRunWritesTheGeneratedSchema(t *testing.T) {
	dir := t.TempDir()
	overlayPath := filepath.Join(dir, "overlay.yaml")
	outputPath := filepath.Join(dir, "kubeconfig.openapi.yaml")
	overlay := repositoryOverlayText(t)
	if err := os.WriteFile(overlayPath, []byte(overlay), 0o644); err != nil {
		t.Fatal(err)
	}

	if err := run([]string{"-overlay", overlayPath, "-output", outputPath}, io.Discard); err != nil {
		t.Fatalf("run: %v", err)
	}

	written, err := os.ReadFile(outputPath)
	if err != nil {
		t.Fatal(err)
	}
	want, err := generate(testInput(t, overlay))
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(written, want) {
		t.Error("the written file differs from the generated document")
	}
	info, err := os.Stat(outputPath)
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode().Perm() != 0o644 {
		t.Errorf("file mode = %v, want 0644", info.Mode().Perm())
	}
	assertOnlyFiles(t, dir, "kubeconfig.openapi.yaml", "overlay.yaml")
}

func TestRunWritesNothingOnError(t *testing.T) {
	dir := t.TempDir()
	overlayPath := filepath.Join(dir, "overlay.yaml")
	if err := os.WriteFile(overlayPath, []byte("Cluster.no-such-field:\n  x-kubesmith-widget: text\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	newOutput := filepath.Join(dir, "new.yaml")
	oldOutput := filepath.Join(dir, "old.yaml")
	if err := os.WriteFile(oldOutput, []byte("old content\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	for _, output := range []string{newOutput, oldOutput} {
		err := run([]string{"-overlay", overlayPath, "-output", output}, io.Discard)
		if err == nil || !strings.Contains(err.Error(), "Cluster.no-such-field") {
			t.Errorf("run with %s: error = %v, want an error that names Cluster.no-such-field", filepath.Base(output), err)
		}
	}

	if _, err := os.Stat(newOutput); !os.IsNotExist(err) {
		t.Errorf("new.yaml exists after a failed run (stat error %v)", err)
	}
	old, err := os.ReadFile(oldOutput)
	if err != nil {
		t.Fatal(err)
	}
	if string(old) != "old content\n" {
		t.Errorf("old.yaml = %q, want it unchanged", old)
	}
	assertOnlyFiles(t, dir, "old.yaml", "overlay.yaml")
}

func TestRunRequiresBothFlags(t *testing.T) {
	for _, args := range [][]string{nil, {"-overlay", "overlay.yaml"}, {"-output", "out.yaml"}} {
		if err := run(args, io.Discard); err == nil || !strings.Contains(err.Error(), "required") {
			t.Errorf("run(%v) error = %v, want an error about the required flags", args, err)
		}
	}
}

func TestRunFailsForAMissingOverlay(t *testing.T) {
	dir := t.TempDir()
	err := run([]string{"-overlay", filepath.Join(dir, "missing.yaml"), "-output", filepath.Join(dir, "out.yaml")}, io.Discard)
	if !os.IsNotExist(err) {
		t.Errorf("error = %v, want a not-exist error", err)
	}
	assertOnlyFiles(t, dir)
}

func TestRelativeName(t *testing.T) {
	tests := []struct{ output, target, want string }{
		{"schema/kubeconfig.openapi.yaml", "schema/overlay.yaml", "overlay.yaml"},
		{"../../schema/kubeconfig.openapi.yaml", "../../schema/overlay.yaml", "overlay.yaml"},
		{"out/schema.yaml", "config/overlay.yaml", "../config/overlay.yaml"},
	}
	for _, test := range tests {
		got, err := relativeName(test.output, test.target)
		if err != nil {
			t.Fatal(err)
		}
		if got != test.want {
			t.Errorf("relativeName(%q, %q) = %q, want %q", test.output, test.target, got, test.want)
		}
	}
}

// assertOnlyFiles checks that dir holds exactly the named files.
func assertOnlyFiles(t *testing.T, dir string, names ...string) {
	t.Helper()
	entries, err := os.ReadDir(dir)
	if err != nil {
		t.Fatal(err)
	}
	var got []string
	for _, entry := range entries {
		got = append(got, entry.Name())
	}
	if strings.Join(got, ",") != strings.Join(names, ",") {
		t.Errorf("files in the folder = %v, want %v", got, names)
	}
}
