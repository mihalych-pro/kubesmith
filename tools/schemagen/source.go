package main

import (
	"fmt"
	"go/ast"
	"go/doc"
	"go/parser"
	"go/token"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
)

// sourceInfo holds the facts that the Go source of the types package gives
// and reflection does not: comments, enum constants and declaration order.
type sourceInfo struct {
	// typeDocs maps a type name to its comment without marker lines.
	typeDocs map[string]string
	// fieldDocs maps a type name and a Go field name to the field comment
	// without marker lines.
	fieldDocs map[string]map[string]string
	// enums maps a named string type to its constant values in source order.
	enums map[string][]string
	// typeOrder lists the type names in declaration order.
	typeOrder []string
}

// loadSource parses the non-test Go files in dir and collects the comments,
// the string constants of each type and the declaration order of the types.
func loadSource(dir string) (*sourceInfo, error) {
	paths, err := filepath.Glob(filepath.Join(dir, "*.go"))
	if err != nil {
		return nil, err
	}
	fset := token.NewFileSet()
	var files []*ast.File
	for _, path := range paths {
		if strings.HasSuffix(path, "_test.go") {
			continue
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return nil, err
		}
		file, err := parser.ParseFile(fset, path, data, parser.ParseComments)
		if err != nil {
			return nil, err
		}
		files = append(files, file)
	}
	if len(files) == 0 {
		return nil, fmt.Errorf("no Go files in %s", dir)
	}
	pkg, err := doc.NewFromFiles(fset, files, typesPackage, doc.AllDecls|doc.PreserveAST)
	if err != nil {
		return nil, err
	}

	info := &sourceInfo{
		typeDocs:  map[string]string{},
		fieldDocs: map[string]map[string]string{},
		enums:     map[string][]string{},
	}
	types := append([]*doc.Type(nil), pkg.Types...)
	sort.SliceStable(types, func(i, j int) bool { return types[i].Decl.Pos() < types[j].Decl.Pos() })
	for _, typ := range types {
		spec := typeSpec(typ)
		if spec == nil {
			continue
		}
		info.typeOrder = append(info.typeOrder, typ.Name)
		info.typeDocs[typ.Name] = cleanComment(typeComment(typ, spec))
		if fields, ok := spec.Type.(*ast.StructType); ok {
			info.fieldDocs[typ.Name] = fieldComments(fields)
		}
		if isStringType(spec) {
			values, err := stringConstants(typ.Consts)
			if err != nil {
				return nil, fmt.Errorf("constants of %s: %w", typ.Name, err)
			}
			if len(values) > 0 {
				info.enums[typ.Name] = values
			}
		}
	}
	return info, nil
}

// typeSpec returns the type specification with the name of typ.
func typeSpec(typ *doc.Type) *ast.TypeSpec {
	for _, spec := range typ.Decl.Specs {
		if ts, ok := spec.(*ast.TypeSpec); ok && ts.Name.Name == typ.Name {
			return ts
		}
	}
	return nil
}

// typeComment returns the comment of the type specification, or the comment
// of the declaration when the specification has none.
func typeComment(typ *doc.Type, spec *ast.TypeSpec) string {
	if text := spec.Doc.Text(); text != "" {
		return text
	}
	return typ.Doc
}

// fieldComments maps each named field to its comment without marker lines.
// A field without a doc comment uses its line comment.
func fieldComments(fields *ast.StructType) map[string]string {
	docs := map[string]string{}
	for _, field := range fields.Fields.List {
		text := field.Doc.Text()
		if text == "" {
			text = field.Comment.Text()
		}
		for _, name := range field.Names {
			docs[name.Name] = cleanComment(text)
		}
	}
	return docs
}

// isStringType reports whether spec declares a type with the underlying type string.
func isStringType(spec *ast.TypeSpec) bool {
	ident, ok := spec.Type.(*ast.Ident)
	return ok && ident.Name == "string"
}

// stringConstants returns the string literal values of the constants in source order.
func stringConstants(values []*doc.Value) ([]string, error) {
	var result []string
	for _, value := range values {
		for _, spec := range value.Decl.Specs {
			valueSpec, ok := spec.(*ast.ValueSpec)
			if !ok {
				continue
			}
			for _, expr := range valueSpec.Values {
				literal, ok := expr.(*ast.BasicLit)
				if !ok || literal.Kind != token.STRING {
					continue
				}
				text, err := strconv.Unquote(literal.Value)
				if err != nil {
					return nil, err
				}
				result = append(result, text)
			}
		}
	}
	return result, nil
}

// cleanComment removes the generator marker lines (such as "+optional") from
// a comment and trims the white space at the start and the end.
func cleanComment(text string) string {
	lines := strings.Split(text, "\n")
	kept := lines[:0]
	for _, line := range lines {
		if strings.HasPrefix(strings.TrimSpace(line), "+") {
			continue
		}
		kept = append(kept, line)
	}
	return strings.TrimSpace(strings.Join(kept, "\n"))
}

// deprecationReason finds a line that starts with "Deprecated:" and returns
// the text after the prefix up to the end of its paragraph.
// The boolean result is false when the comment has no such line.
func deprecationReason(text string) (string, bool) {
	lines := strings.Split(text, "\n")
	for i, line := range lines {
		rest, found := strings.CutPrefix(strings.TrimSpace(line), "Deprecated:")
		if !found {
			continue
		}
		parts := []string{rest}
		for _, next := range lines[i+1:] {
			if strings.TrimSpace(next) == "" {
				break
			}
			parts = append(parts, next)
		}
		return strings.Join(strings.Fields(strings.Join(parts, " ")), " "), true
	}
	return "", false
}
