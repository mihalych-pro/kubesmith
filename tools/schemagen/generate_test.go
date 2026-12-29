package main

import (
	"bytes"
	"reflect"
	"slices"
	"sort"
	"strings"
	"testing"
)

func TestEveryJSONKeyIsAPropertyWithItsType(t *testing.T) {
	components := componentsOf(t, generateDocument(t, ""))
	seen := map[reflect.Type]bool{}
	checkStruct(t, components, rootType, seen)

	var structNames []string
	for typ := range seen {
		structNames = append(structNames, typ.Name())
	}
	var componentNames []string
	for name := range components {
		componentNames = append(componentNames, name)
	}
	sort.Strings(structNames)
	sort.Strings(componentNames)
	if !slices.Equal(structNames, componentNames) {
		t.Errorf("components = %v, want one per struct type %v", componentNames, structNames)
	}
}

// checkStruct checks that the component of a struct type has exactly the JSON
// keys of the struct as properties, each with the schema of its Go type.
func checkStruct(t *testing.T, components map[string]any, typ reflect.Type, seen map[reflect.Type]bool) {
	t.Helper()
	typ = elementType(typ)
	if typ.Kind() != reflect.Struct || typ.PkgPath() != typesPackage || seen[typ] {
		return
	}
	seen[typ] = true
	component := mapAt(t, components, typ.Name())
	properties := mapAt(t, component, "properties")
	keys := map[string]bool{}
	for i := range typ.NumField() {
		field := typ.Field(i)
		key := jsonKey(field)
		if key == "" {
			continue
		}
		keys[key] = true
		property, ok := properties[key].(map[string]any)
		if !ok {
			t.Errorf("%s.%s is missing", typ.Name(), key)
			continue
		}
		checkSchemaType(t, typ.Name()+"."+key, field.Type, property)
		checkStruct(t, components, field.Type, seen)
	}
	for key := range properties {
		if !keys[key] {
			t.Errorf("%s.%s has no Go field", typ.Name(), key)
		}
	}
}

// checkSchemaType checks that schema describes values of the Go type goType.
func checkSchemaType(t *testing.T, path string, goType reflect.Type, schema map[string]any) {
	t.Helper()
	if goType.Kind() == reflect.Pointer {
		goType = goType.Elem()
	}
	switch {
	case goType == rawExtensionType:
		if schema["type"] != nil || schema["$ref"] != nil {
			t.Errorf("%s = %v, want an open schema", path, schema)
		}
	case goType.Kind() == reflect.Slice && goType.Elem().Kind() == reflect.Uint8:
		if schema["type"] != "string" || schema["contentEncoding"] != "base64" {
			t.Errorf("%s = %v, want a base64 string", path, schema)
		}
	case goType.Kind() == reflect.String:
		expectKeyword(t, path, schema, "type", "string")
	case goType.Kind() == reflect.Bool:
		expectKeyword(t, path, schema, "type", "boolean")
	case (goType.Kind() >= reflect.Int && goType.Kind() <= reflect.Int64) || (goType.Kind() >= reflect.Uint && goType.Kind() <= reflect.Uintptr):
		expectKeyword(t, path, schema, "type", "integer")
	case goType.Kind() == reflect.Slice:
		expectKeyword(t, path, schema, "type", "array")
		checkSchemaType(t, path+"[]", goType.Elem(), mapAt(t, schema, "items"))
	case goType.Kind() == reflect.Map:
		expectKeyword(t, path, schema, "type", "object")
		checkSchemaType(t, path+"{}", goType.Elem(), mapAt(t, schema, "additionalProperties"))
	case goType.Kind() == reflect.Struct:
		expectKeyword(t, path, schema, "$ref", componentsPrefix+goType.Name())
	default:
		t.Errorf("%s has the Go type %s that the test does not know", path, goType)
	}
}

func expectKeyword(t *testing.T, path string, schema map[string]any, key string, want any) {
	t.Helper()
	if schema[key] != want {
		t.Errorf("%s: %s = %v, want %v", path, key, schema[key], want)
	}
}

func TestDescriptionsHaveNoMarkerLines(t *testing.T) {
	document := generateDocument(t, "")
	var descriptions []string
	collectValues(document, "description", func(value any) {
		if text, ok := value.(string); ok {
			descriptions = append(descriptions, text)
		}
	})
	if len(descriptions) < 50 {
		t.Fatalf("found %d descriptions, want the Go comments of all fields", len(descriptions))
	}
	for _, text := range descriptions {
		for _, line := range strings.Split(text, "\n") {
			if strings.HasPrefix(strings.TrimSpace(line), "+") {
				t.Errorf("description has the marker line %q", line)
			}
		}
	}
	interactiveMode := propertyOf(t, document, "ExecConfig", "interactiveMode")["description"].(string)
	if !strings.HasSuffix(interactiveMode, "Otherwise, this field is required.") {
		t.Errorf("ExecConfig.interactiveMode description ends with %q", interactiveMode[len(interactiveMode)-40:])
	}
}

func TestEnumComesFromStringConstants(t *testing.T) {
	property := propertyOf(t, generateDocument(t, ""), "ExecConfig", "interactiveMode")
	want := []any{"Never", "IfAvailable", "Always"}
	if !reflect.DeepEqual(property["enum"], want) {
		t.Errorf("ExecConfig.interactiveMode enum = %v, want %v", property["enum"], want)
	}
}

func TestSecretMarksComeFromDatapolicyTags(t *testing.T) {
	got := secretPaths(t, generateDocument(t, ""))
	want := []string{"AuthInfo.client-key-data", "AuthInfo.password", "AuthInfo.token"}
	if !slices.Equal(got, want) {
		t.Errorf("secret paths = %v, want %v", got, want)
	}
}

// secretPaths lists the sorted <Component>.<property> paths with x-kubesmith-secret: true.
func secretPaths(t *testing.T, document map[string]any) []string {
	t.Helper()
	var paths []string
	for name, component := range componentsOf(t, document) {
		properties := mapAt(t, component.(map[string]any), "properties")
		for key, property := range properties {
			if property.(map[string]any)[extensionSecret] == true {
				paths = append(paths, name+"."+key)
			}
		}
	}
	sort.Strings(paths)
	return paths
}

func TestDeprecatedCommentsMarkFieldAndType(t *testing.T) {
	document := generateDocument(t, "")
	marked := map[string]map[string]any{
		"Config.preferences": propertyOf(t, document, "Config", "preferences"),
		"Preferences":        mapAt(t, componentsOf(t, document), "Preferences"),
	}
	for path, schema := range marked {
		if schema["deprecated"] != true {
			t.Errorf("%s: deprecated = %v, want true", path, schema["deprecated"])
		}
		reason, _ := schema[extensionDeprecated].(string)
		if !strings.Contains(reason, "deprecated in v1.34") || strings.HasPrefix(reason, "Deprecated:") {
			t.Errorf("%s: %s = %q, want the reason after the prefix", path, extensionDeprecated, reason)
		}
	}
	if propertyOf(t, document, "Cluster", "server")["deprecated"] != nil {
		t.Error("Cluster.server is marked deprecated")
	}
}

func TestNothingIsRequiredWithoutOverlay(t *testing.T) {
	for name, component := range componentsOf(t, generateDocument(t, "")) {
		if required, ok := component.(map[string]any)["required"]; ok {
			t.Errorf("%s: required = %v, want no required keys", name, required)
		}
	}
}

func TestEveryComponentAllowsUnknownProperties(t *testing.T) {
	for name, component := range componentsOf(t, generateDocument(t, "")) {
		if value := component.(map[string]any)["additionalProperties"]; value != true {
			t.Errorf("%s: additionalProperties = %v, want true", name, value)
		}
	}
}

func TestReferencesPointToComponents(t *testing.T) {
	document := generateDocument(t, "")
	components := componentsOf(t, document)
	count := 0
	collectValues(document, "$ref", func(value any) {
		count++
		name, ok := strings.CutPrefix(value.(string), componentsPrefix)
		if !ok || components[name] == nil {
			t.Errorf("$ref %v does not point to a component", value)
		}
	})
	if count == 0 {
		t.Fatal("the document has no references")
	}
	if components["RawExtension"] != nil {
		t.Error("RawExtension is a component, want an inline open schema")
	}
	collectValues(document, "$defs", func(any) { t.Error("the document has $defs") })
}

func TestInfoAndHeaderNameTheSource(t *testing.T) {
	in := testInput(t, "")
	data, err := generate(in)
	if err != nil {
		t.Fatal(err)
	}
	header := "# Code generated by tools/schemagen. DO NOT EDIT.\n# Source: k8s.io/client-go " + in.clientGoVersion + ", package tools/clientcmd/api/v1.\n# Overlay: overlay.yaml\n"
	if !bytes.HasPrefix(data, []byte(header)) {
		t.Errorf("document starts with %q, want %q", data[:len(header)], header)
	}
	document := generateDocument(t, "")
	if document["openapi"] != openAPIVersion {
		t.Errorf("openapi = %v, want %s", document["openapi"], openAPIVersion)
	}
	source := mapAt(t, mapAt(t, document, "info"), "x-source")
	want := map[string]any{"module": "k8s.io/client-go", "version": in.clientGoVersion}
	if !reflect.DeepEqual(source, want) {
		t.Errorf("info.x-source = %v, want %v", source, want)
	}
}

func TestComponentsAndPropertiesKeepTheGoOrder(t *testing.T) {
	data, err := generate(testInput(t, ""))
	if err != nil {
		t.Fatal(err)
	}
	text := string(data)
	ordered := []string{
		"\n    Config:\n", "\n    Preferences:\n", "\n    Cluster:\n", "\n    AuthInfo:\n",
		"\n        client-certificate:\n", "\n        client-certificate-data:\n", "\n        client-key:\n",
		"\n    ExecConfig:\n", "\n        command:\n", "\n        args:\n", "\n        env:\n",
	}
	last := -1
	for _, part := range ordered {
		index := strings.Index(text, part)
		if index <= last {
			t.Fatalf("%q is at %d, want after %d", part, index, last)
		}
		last = index
	}
}

func TestTwoRunsGiveTheSameBytes(t *testing.T) {
	in := testInput(t, repositoryOverlayText(t))
	first, err := generate(in)
	if err != nil {
		t.Fatal(err)
	}
	second, err := generate(in)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(first, second) {
		t.Error("two runs with the same input give different bytes")
	}
}

// collectValues calls visit for the value of each key named key in node and its children.
func collectValues(node any, key string, visit func(any)) {
	switch value := node.(type) {
	case map[string]any:
		for name, child := range value {
			if name == key {
				visit(child)
			}
			collectValues(child, key, visit)
		}
	case []any:
		for _, child := range value {
			collectValues(child, key, visit)
		}
	}
}
