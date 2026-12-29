package main

import (
	"os"
	"path/filepath"
	"sync"
	"testing"

	"go.yaml.in/yaml/v3"
)

// repositoryOverlay is the overlay that the task schema-generate uses.
const repositoryOverlay = "../../schema/overlay.yaml"

var clientGo = sync.OnceValues(func() (moduleInfo, error) {
	return findModule(clientGoModule)
})

// testInput returns the generator input for the pinned client-go and the given overlay.
func testInput(t *testing.T, overlay string) input {
	t.Helper()
	module, err := clientGo()
	if err != nil {
		t.Fatalf("find client-go: %v", err)
	}
	return input{
		sourceDir:       filepath.Join(module.Dir, filepath.FromSlash(typesFolder)),
		clientGoVersion: module.Version,
		overlay:         []byte(overlay),
		overlayName:     "overlay.yaml",
	}
}

// repositoryOverlayText reads the overlay of the repository.
func repositoryOverlayText(t *testing.T) string {
	t.Helper()
	data, err := os.ReadFile(repositoryOverlay)
	if err != nil {
		t.Fatalf("read overlay: %v", err)
	}
	return string(data)
}

// generateDocument runs the generator and decodes its output.
func generateDocument(t *testing.T, overlay string) map[string]any {
	t.Helper()
	data, err := generate(testInput(t, overlay))
	if err != nil {
		t.Fatalf("generate: %v", err)
	}
	var document map[string]any
	if err := yaml.Unmarshal(data, &document); err != nil {
		t.Fatalf("decode the generated document: %v", err)
	}
	return document
}

// componentsOf returns components.schemas of a decoded document.
func componentsOf(t *testing.T, document map[string]any) map[string]any {
	t.Helper()
	return mapAt(t, mapAt(t, document, "components"), "schemas")
}

// propertyOf returns the schema of one property of a component.
func propertyOf(t *testing.T, document map[string]any, component, property string) map[string]any {
	t.Helper()
	return mapAt(t, mapAt(t, mapAt(t, componentsOf(t, document), component), "properties"), property)
}

// mapAt returns the map under key, or fails the test.
func mapAt(t *testing.T, parent map[string]any, key string) map[string]any {
	t.Helper()
	value, ok := parent[key].(map[string]any)
	if !ok {
		t.Fatalf("key %q is %T, want a map", key, parent[key])
	}
	return value
}
