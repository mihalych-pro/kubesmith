package main

import (
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"go.yaml.in/yaml/v3"
)

var helpLanguages = []string{"en", "ru", "es", "de", "zh"}

// helpReport compares every schema property and enum value with the five help catalogs.
func helpReport(schemaPath, helpDir string) (string, map[string][]string, error) {
	schemaData, err := os.ReadFile(schemaPath)
	if err != nil {
		return "", nil, err
	}
	expected, err := schemaHelpPaths(schemaData)
	if err != nil {
		return "", nil, err
	}
	missing := make(map[string][]string)
	for _, language := range helpLanguages {
		path := filepath.Join(helpDir, language+".yaml")
		data, err := os.ReadFile(path)
		if err != nil {
			return "", nil, fmt.Errorf("read %s help catalog: %w", language, err)
		}
		keys, err := helpCatalogKeys(data)
		if err != nil {
			return "", nil, fmt.Errorf("parse %s help catalog: %w", language, err)
		}
		for _, key := range expected {
			if !keys[key] {
				missing[key] = append(missing[key], language)
			}
		}
	}
	var b strings.Builder
	if len(missing) == 0 {
		fmt.Fprintf(&b, "schema help is complete\npaths: %d\nlanguages: %s\n", len(expected), strings.Join(helpLanguages, ", "))
		return b.String(), missing, nil
	}
	keys := make([]string, 0, len(missing))
	for key := range missing {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	fmt.Fprintf(&b, "schema help is incomplete\nmissing paths:\n")
	for _, key := range keys {
		languages := append([]string(nil), missing[key]...)
		sort.Strings(languages)
		fmt.Fprintf(&b, "- %s: %s\n", key, strings.Join(languages, ", "))
	}
	return b.String(), missing, nil
}

func schemaHelpPaths(data []byte) ([]string, error) {
	var document map[string]any
	if err := yaml.Unmarshal(data, &document); err != nil {
		return nil, fmt.Errorf("parse schema: %w", err)
	}
	components, ok := document["components"].(map[string]any)
	if !ok {
		return nil, fmt.Errorf("schema has no components map")
	}
	schemas, ok := components["schemas"].(map[string]any)
	if !ok {
		return nil, fmt.Errorf("schema has no components.schemas map")
	}
	paths := make([]string, 0)
	for component, raw := range schemas {
		value, ok := raw.(map[string]any)
		if !ok {
			return nil, fmt.Errorf("schema component %s is not a map", component)
		}
		properties, ok := value["properties"].(map[string]any)
		if !ok {
			continue
		}
		for property, propertyRaw := range properties {
			path := component + "." + property
			paths = append(paths, path)
			propertyMap, ok := propertyRaw.(map[string]any)
			if !ok {
				continue
			}
			enum, ok := propertyMap["enum"].([]any)
			if !ok {
				continue
			}
			for _, item := range enum {
				paths = append(paths, path+".enum."+fmt.Sprint(item))
			}
		}
	}
	sort.Strings(paths)
	return paths, nil
}

func helpCatalogKeys(data []byte) (map[string]bool, error) {
	var document map[string]any
	if err := yaml.Unmarshal(data, &document); err != nil {
		return nil, err
	}
	if document == nil {
		return nil, fmt.Errorf("catalog is empty")
	}
	keys := make(map[string]bool, len(document))
	for key, value := range document {
		if _, ok := value.(map[string]any); !ok {
			return nil, fmt.Errorf("entry %s is not a map", key)
		}
		keys[key] = true
	}
	return keys, nil
}
