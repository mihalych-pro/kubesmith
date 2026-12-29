package main

import (
	"fmt"
	"reflect"
	"strings"

	"github.com/invopop/jsonschema"
	"k8s.io/apimachinery/pkg/runtime"
	clientcmdv1 "k8s.io/client-go/tools/clientcmd/api/v1"
)

const (
	clientGoModule = "k8s.io/client-go"
	// typesPackage is the import path of the reflected kubeconfig types.
	typesPackage = clientGoModule + "/tools/clientcmd/api/v1"
	// typesFolder is the folder of typesPackage inside the client-go module.
	typesFolder = "tools/clientcmd/api/v1"

	definitionsPrefix = "#/$defs/"
	componentsPrefix  = "#/components/schemas/"

	extensionSecret     = "x-kubesmith-secret"
	extensionDeprecated = "x-kubesmith-deprecated"
)

var (
	rootType         = reflect.TypeFor[clientcmdv1.Config]()
	rawExtensionType = reflect.TypeFor[runtime.RawExtension]()
)

// components holds the reflected schemas by component name and the order in
// which the document lists them.
type components struct {
	schemas map[string]*jsonschema.Schema
	order   []string
}

// reflectComponents reflects the kubeconfig types into one schema per struct
// type and adds the facts from the Go source: descriptions, enums, secret
// fields and deprecations.
func reflectComponents(src *sourceInfo) (*components, error) {
	reflector := &jsonschema.Reflector{
		Anonymous:                  true,
		AllowAdditionalProperties:  true,
		RequiredFromJSONSchemaTags: true,
		LookupComment:              src.lookupComment,
		Mapper:                     mapOpenTypes,
	}
	root := reflector.ReflectFromType(rootType)

	result := &components{schemas: map[string]*jsonschema.Schema(root.Definitions)}
	for name, schema := range result.schemas {
		if _, ok := src.typeDocs[name]; !ok {
			return nil, fmt.Errorf("type %s is not declared in %s; map it to a schema", name, typesPackage)
		}
		if schema.Type == "object" && schema.AdditionalProperties == nil {
			schema.AdditionalProperties = jsonschema.TrueSchema
		}
		rewriteRefs(schema)
	}
	for _, name := range src.typeOrder {
		if _, ok := result.schemas[name]; ok {
			result.order = append(result.order, name)
		}
	}
	if err := addSourceFacts(result.schemas, src, rootType, map[reflect.Type]bool{}); err != nil {
		return nil, err
	}
	return result, nil
}

// lookupComment gives the reflector the comment of a type or of a field of a
// type in the types package.
func (src *sourceInfo) lookupComment(t reflect.Type, field string) string {
	if t.PkgPath() != typesPackage {
		return ""
	}
	if field == "" {
		return src.typeDocs[t.Name()]
	}
	return src.fieldDocs[t.Name()][field]
}

// mapOpenTypes maps runtime.RawExtension to an open schema, because an
// extension can hold any value.
func mapOpenTypes(t reflect.Type) *jsonschema.Schema {
	if t == rawExtensionType {
		return &jsonschema.Schema{}
	}
	return nil
}

// rewriteRefs changes each "#/$defs/<Name>" reference in schema and in its
// subschemas to "#/components/schemas/<Name>".
func rewriteRefs(schema *jsonschema.Schema) {
	if schema == nil {
		return
	}
	if name, ok := strings.CutPrefix(schema.Ref, definitionsPrefix); ok {
		schema.Ref = componentsPrefix + name
	}
	if schema.Properties != nil {
		for pair := schema.Properties.Oldest(); pair != nil; pair = pair.Next() {
			rewriteRefs(pair.Value)
		}
	}
	rewriteRefs(schema.Items)
	rewriteRefs(schema.AdditionalProperties)
}

// addSourceFacts walks the struct types from t and marks the properties of
// their components: a datapolicy tag gives a secret mark, a "Deprecated:"
// comment gives a deprecation, and a named string type with constants gives
// an enum. A type comment with "Deprecated:" marks the component.
func addSourceFacts(schemas map[string]*jsonschema.Schema, src *sourceInfo, t reflect.Type, seen map[reflect.Type]bool) error {
	t = elementType(t)
	if t.Kind() != reflect.Struct || t.PkgPath() != typesPackage || seen[t] {
		return nil
	}
	seen[t] = true
	component, ok := schemas[t.Name()]
	if !ok {
		return fmt.Errorf("no schema for type %s", t.Name())
	}
	markDeprecated(component, src.typeDocs[t.Name()])

	for i := range t.NumField() {
		field := t.Field(i)
		key := jsonKey(field)
		if key == "" {
			continue
		}
		property, ok := component.Properties.Get(key)
		if !ok {
			return fmt.Errorf("no property %s in schema %s", key, t.Name())
		}
		if _, ok := field.Tag.Lookup("datapolicy"); ok {
			setExtension(property, extensionSecret, true)
		}
		markDeprecated(property, src.fieldDocs[t.Name()][field.Name])
		if values := enumValues(src, field.Type); len(values) > 0 {
			property.Enum = values
		}
		if err := addSourceFacts(schemas, src, field.Type, seen); err != nil {
			return err
		}
	}
	return nil
}

// elementType removes pointers, slices and maps from t and returns the type
// of the values that t holds.
func elementType(t reflect.Type) reflect.Type {
	for {
		switch t.Kind() {
		case reflect.Pointer, reflect.Slice, reflect.Array, reflect.Map:
			t = t.Elem()
		default:
			return t
		}
	}
}

// jsonKey returns the JSON key of an exported field, or "" when encoding/json
// skips the field.
func jsonKey(field reflect.StructField) string {
	if !field.IsExported() {
		return ""
	}
	name, _, _ := strings.Cut(field.Tag.Get("json"), ",")
	switch name {
	case "-":
		return ""
	case "":
		return field.Name
	default:
		return name
	}
}

// enumValues returns the constants of a named string type of the types
// package, or nil for any other type.
func enumValues(src *sourceInfo, t reflect.Type) []any {
	if t.Kind() == reflect.Pointer {
		t = t.Elem()
	}
	if t.Kind() != reflect.String || t.PkgPath() != typesPackage {
		return nil
	}
	var values []any
	for _, value := range src.enums[t.Name()] {
		values = append(values, value)
	}
	return values
}

// markDeprecated sets the deprecation keywords on schema when the comment has
// a "Deprecated:" line.
func markDeprecated(schema *jsonschema.Schema, comment string) {
	reason, ok := deprecationReason(comment)
	if !ok {
		return
	}
	schema.Deprecated = true
	if reason != "" {
		setExtension(schema, extensionDeprecated, reason)
	}
}

// setExtension sets one extension keyword on schema.
func setExtension(schema *jsonschema.Schema, key string, value any) {
	if schema.Extras == nil {
		schema.Extras = map[string]any{}
	}
	schema.Extras[key] = value
}
