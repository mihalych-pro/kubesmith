package main

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"go.yaml.in/yaml/v3"
)

// driftReport describes the generated and committed schema without writing either file.
func driftReport(overlayPath, schemaPath string) (string, bool, error) {
	generated, version, err := generateForPaths(overlayPath, schemaPath)
	if err != nil {
		return "", false, err
	}
	committed, err := os.ReadFile(schemaPath)
	if err != nil {
		return "", false, err
	}
	if bytes.Equal(generated, committed) {
		return fmt.Sprintf("schema is current\nclient-go: %s\npath: %s\n", version, schemaPath), false, nil
	}
	paths, err := changedSchemaPaths(committed, generated)
	if err != nil {
		return "", false, err
	}
	var b strings.Builder
	fmt.Fprintf(&b, "schema drift detected\nclient-go: %s\npath: %s\nchanged paths:\n", version, schemaPath)
	for _, path := range paths {
		fmt.Fprintf(&b, "- %s\n", path)
	}
	return b.String(), true, nil
}

func generateForPaths(overlayPath, outputPath string) ([]byte, string, error) {
	module, err := findModule(clientGoModule)
	if err != nil {
		return nil, "", err
	}
	overlay, err := os.ReadFile(overlayPath)
	if err != nil {
		return nil, "", err
	}
	overlayName, err := relativeName(outputPath, overlayPath)
	if err != nil {
		return nil, "", err
	}
	data, err := generate(input{
		sourceDir:       filepath.Join(module.Dir, filepath.FromSlash(typesFolder)),
		clientGoVersion: module.Version,
		overlay:         overlay,
		overlayName:     overlayName,
	})
	return data, module.Version, err
}

func changedSchemaPaths(oldData, newData []byte) ([]string, error) {
	var oldValue, newValue any
	if err := yaml.Unmarshal(oldData, &oldValue); err != nil {
		return nil, fmt.Errorf("parse committed schema: %w", err)
	}
	if err := yaml.Unmarshal(newData, &newValue); err != nil {
		return nil, fmt.Errorf("parse generated schema: %w", err)
	}
	paths := map[string]bool{}
	collectDifferences(oldValue, newValue, "", paths)
	result := make([]string, 0, len(paths))
	for path := range paths {
		result = append(result, path)
	}
	sort.Strings(result)
	return result, nil
}

func collectDifferences(oldValue, newValue any, path string, paths map[string]bool) {
	oldMap, oldOK := oldValue.(map[string]any)
	newMap, newOK := newValue.(map[string]any)
	if oldOK && newOK {
		keys := map[string]bool{}
		for key := range oldMap {
			keys[key] = true
		}
		for key := range newMap {
			keys[key] = true
		}
		for key := range keys {
			child := key
			if path != "" {
				child = path + "." + key
			}
			oldChild, oldExists := oldMap[key]
			newChild, newExists := newMap[key]
			if !oldExists || !newExists {
				paths[child] = true
				continue
			}
			collectDifferences(oldChild, newChild, child, paths)
		}
		return
	}
	oldList, oldListOK := oldValue.([]any)
	newList, newListOK := newValue.([]any)
	if oldListOK && newListOK {
		if len(oldList) != len(newList) {
			paths[path] = true
		}
		limit := len(oldList)
		if len(newList) < limit {
			limit = len(newList)
		}
		for i := 0; i < limit; i++ {
			collectDifferences(oldList[i], newList[i], fmt.Sprintf("%s[%d]", path, i), paths)
		}
		return
	}
	if fmt.Sprint(oldValue) != fmt.Sprint(newValue) {
		if path == "" {
			path = "<document>"
		}
		paths[path] = true
	}
}
