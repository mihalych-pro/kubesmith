package main

import (
	"errors"
	"fmt"
	"slices"
	"strings"

	"github.com/invopop/jsonschema"
	"go.yaml.in/yaml/v3"
)

const (
	keyRequired            = "required"
	extensionWidget        = "x-kubesmith-widget"
	extensionExclusive     = "x-kubesmith-mutually-exclusive"
	extensionSince         = "x-kubesmith-since"
	extensionOverlayPrefix = "x-kubesmith-"

	tagBool   = "!!bool"
	tagString = "!!str"
)

// widgets lists the values of x-kubesmith-widget that the editors know.
var widgets = []string{"bool", "enum", "file-or-data", "kv-list", "string-list", "text"}

// overlayEntry is one path of the overlay with the keys to merge into the
// schema at that path, in file order.
type overlayEntry struct {
	path      string
	line      int
	component string
	property  string
	keys      []overlayKey
}

// overlayKey is one key of an overlay entry with its YAML value.
type overlayKey struct {
	name  string
	value *yaml.Node
}

// parseOverlay reads the overlay YAML: a map from a schema path to a map of
// keys. An empty document gives no entries. A path that occurs two times and
// a key that occurs two times in one entry are errors.
func parseOverlay(data []byte) ([]overlayEntry, error) {
	var document yaml.Node
	if err := yaml.Unmarshal(data, &document); err != nil {
		return nil, fmt.Errorf("read overlay: %w", err)
	}
	if len(document.Content) == 0 {
		return nil, nil
	}
	root := document.Content[0]
	if root.Kind != yaml.MappingNode {
		return nil, fmt.Errorf("overlay line %d: the overlay must be a map from a schema path to keys", root.Line)
	}
	var entries []overlayEntry
	var errs []error
	pathLines := map[string]int{}
	for i := 0; i < len(root.Content); i += 2 {
		pathNode, keysNode := root.Content[i], root.Content[i+1]
		if first, ok := pathLines[pathNode.Value]; ok {
			errs = append(errs, fmt.Errorf("overlay line %d: path %q: the path is already at line %d", pathNode.Line, pathNode.Value, first))
			continue
		}
		pathLines[pathNode.Value] = pathNode.Line
		if keysNode.Kind != yaml.MappingNode {
			errs = append(errs, fmt.Errorf("overlay line %d: path %q: the value must be a map of keys", pathNode.Line, pathNode.Value))
			continue
		}
		component, property, _ := strings.Cut(pathNode.Value, ".")
		entry := overlayEntry{path: pathNode.Value, line: pathNode.Line, component: component, property: property}
		keyLines := map[string]int{}
		for j := 0; j < len(keysNode.Content); j += 2 {
			keyNode := keysNode.Content[j]
			if first, ok := keyLines[keyNode.Value]; ok {
				errs = append(errs, fmt.Errorf("overlay line %d: path %q: key %s is already at line %d", keyNode.Line, pathNode.Value, keyNode.Value, first))
				continue
			}
			keyLines[keyNode.Value] = keyNode.Line
			entry.keys = append(entry.keys, overlayKey{name: keyNode.Value, value: keysNode.Content[j+1]})
		}
		entries = append(entries, entry)
	}
	if err := errors.Join(errs...); err != nil {
		return nil, err
	}
	return entries, nil
}

// applyOverlay checks each overlay entry against the components and merges
// its keys. It returns one error per wrong path or key; each error names the
// path and the line. On error the components can be partly changed.
func applyOverlay(result *components, entries []overlayEntry) error {
	var errs []error
	for _, entry := range entries {
		if err := applyEntry(result, entry); err != nil {
			errs = append(errs, fmt.Errorf("overlay line %d: path %q: %w", entry.line, entry.path, err))
		}
	}
	return errors.Join(errs...)
}

// applyEntry merges the keys of one overlay entry into its component or property.
func applyEntry(result *components, entry overlayEntry) error {
	component, ok := result.schemas[entry.component]
	if !ok {
		return fmt.Errorf("no component %s", entry.component)
	}
	var property *jsonschema.Schema
	if entry.property != "" {
		property, ok = component.Properties.Get(entry.property)
		if !ok {
			return fmt.Errorf("no property %s in component %s", entry.property, entry.component)
		}
	}
	for _, key := range entry.keys {
		var err error
		if property == nil {
			err = applyComponentKey(component, key)
		} else {
			err = applyPropertyKey(result.schemas, property, key)
		}
		if err != nil {
			return fmt.Errorf("key %s (line %d): %w", key.name, key.value.Line, err)
		}
	}
	return nil
}

// applyComponentKey checks one key of a component path and merges it into
// the component. Only required and x-kubesmith-mutually-exclusive belong here.
func applyComponentKey(component *jsonschema.Schema, key overlayKey) error {
	switch key.name {
	case keyRequired:
		names, err := propertyNames(component, key.value)
		if err != nil {
			return err
		}
		for _, name := range names {
			if !slices.Contains(component.Required, name) {
				component.Required = append(component.Required, name)
			}
		}
		return nil
	case extensionExclusive:
		groups, err := exclusiveGroups(component, key.value)
		if err != nil {
			return err
		}
		setExtension(component, key.name, groups)
		return nil
	case extensionSecret, extensionWidget, extensionSince:
		return errors.New("set this extension on a property path")
	}
	return unknownKey(key.name)
}

// applyPropertyKey checks one key of a property path and merges it into the
// property. Only x-kubesmith-secret, x-kubesmith-widget and x-kubesmith-since
// belong here.
func applyPropertyKey(schemas map[string]*jsonschema.Schema, property *jsonschema.Schema, key overlayKey) error {
	switch key.name {
	case extensionSecret:
		var secret bool
		if !isScalar(key.value, tagBool) || key.value.Decode(&secret) != nil || !secret {
			return errors.New("the value must be the YAML boolean true")
		}
		setExtension(property, key.name, true)
		return nil
	case extensionWidget:
		if !isScalar(key.value, tagString) || !slices.Contains(widgets, key.value.Value) {
			return fmt.Errorf("the value must be one of %s", strings.Join(widgets, ", "))
		}
		if !widgetFits(key.value.Value, property, schemas) {
			return fmt.Errorf("the widget %s does not fit a property of this type", key.value.Value)
		}
		setExtension(property, key.name, key.value.Value)
		return nil
	case extensionSince:
		if !isScalar(key.value, tagString) || !strings.HasPrefix(key.value.Value, "v") {
			return errors.New("the value must be a version string such as v1.26")
		}
		setExtension(property, key.name, key.value.Value)
		return nil
	case keyRequired, extensionExclusive:
		return errors.New("set this key on the component path")
	}
	return unknownKey(key.name)
}

// unknownKey returns the error for a key that the overlay does not allow.
func unknownKey(name string) error {
	if strings.HasPrefix(name, extensionOverlayPrefix) {
		return fmt.Errorf("unknown extension; known extensions are %s, %s, %s, %s", extensionSecret, extensionWidget, extensionExclusive, extensionSince)
	}
	return fmt.Errorf("not allowed; allowed keys are %s and %s* extensions", keyRequired, extensionOverlayPrefix)
}

// isScalar reports whether node is a scalar with the given resolved tag.
// A quoted "true" or a YAML 1.1 word such as yes has the tag !!str, not !!bool.
func isScalar(node *yaml.Node, tag string) bool {
	return node.Kind == yaml.ScalarNode && node.ShortTag() == tag
}

// widgetFits reports whether a widget can edit the property:
//
//	bool          a boolean
//	enum          a property with enum values
//	text          a string
//	file-or-data  a string
//	string-list   an array of strings
//	kv-list       a map (object with a value schema), or an array of
//	              components with the properties name and value
func widgetFits(widget string, property *jsonschema.Schema, schemas map[string]*jsonschema.Schema) bool {
	switch widget {
	case "bool":
		return property.Type == "boolean"
	case "enum":
		return len(property.Enum) > 0
	case "text", "file-or-data":
		return property.Type == "string"
	case "string-list":
		return property.Type == "array" && property.Items != nil && property.Items.Type == "string"
	case "kv-list":
		if property.Type == "object" && property.AdditionalProperties != nil && property.AdditionalProperties != jsonschema.TrueSchema {
			return true
		}
		return property.Type == "array" && property.Items != nil && isNameValueComponent(property.Items, schemas)
	}
	return false
}

// isNameValueComponent reports whether schema refers to a component that has
// the properties name and value.
func isNameValueComponent(schema *jsonschema.Schema, schemas map[string]*jsonschema.Schema) bool {
	name, ok := strings.CutPrefix(schema.Ref, componentsPrefix)
	if !ok {
		return false
	}
	component, ok := schemas[name]
	if !ok || component.Properties == nil {
		return false
	}
	_, hasName := component.Properties.Get("name")
	_, hasValue := component.Properties.Get("value")
	return hasName && hasValue
}

// propertyNames decodes a list of property names and checks that each name
// is a property of component.
func propertyNames(component *jsonschema.Schema, node *yaml.Node) ([]string, error) {
	if node.Kind != yaml.SequenceNode {
		return nil, errors.New("the value must be a list of property names")
	}
	names := make([]string, 0, len(node.Content))
	for _, item := range node.Content {
		if !isScalar(item, tagString) {
			return nil, errors.New("the value must be a list of property names")
		}
		if _, ok := component.Properties.Get(item.Value); !ok {
			return nil, fmt.Errorf("no property %s in the component", item.Value)
		}
		names = append(names, item.Value)
	}
	return names, nil
}

// exclusiveGroups decodes a list of groups. Each group is a list of at least
// two property names of component.
func exclusiveGroups(component *jsonschema.Schema, node *yaml.Node) ([][]string, error) {
	if node.Kind != yaml.SequenceNode || len(node.Content) == 0 {
		return nil, errors.New("the value must be a list of groups of property names")
	}
	groups := make([][]string, 0, len(node.Content))
	for _, groupNode := range node.Content {
		names, err := propertyNames(component, groupNode)
		if err != nil {
			return nil, err
		}
		if len(names) < 2 {
			return nil, errors.New("each group must name at least two properties")
		}
		groups = append(groups, names)
	}
	return groups, nil
}
