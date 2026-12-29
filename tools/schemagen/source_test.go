package main

import (
	"strings"
	"testing"
)

func TestCleanComment(t *testing.T) {
	tests := []struct{ name, in, want string }{
		{"marker after text", "Token is the bearer token.\n+optional\n", "Token is the bearer token."},
		{"marker between paragraphs", "First.\n+optional\nSecond.", "First.\nSecond."},
		{"marker with leading space", "Kind.\n +k8s:conversion-gen=false\n+optional\n", "Kind."},
		{"type marker", "Config holds the data.\n+k8s:deepcopy-gen:interfaces=k8s.io/apimachinery/pkg/runtime.Object\n", "Config holds the data."},
		{"paragraphs stay", "First.\n\nSecond.\n", "First.\n\nSecond."},
		{"plus inside a line stays", "Use a+b here.\n", "Use a+b here."},
		{"only markers", "+optional\n", ""},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if got := cleanComment(test.in); got != test.want {
				t.Errorf("cleanComment(%q) = %q, want %q", test.in, got, test.want)
			}
		})
	}
}

func TestDeprecationReason(t *testing.T) {
	tests := []struct {
		name   string
		in     string
		want   string
		wantOK bool
	}{
		{"no deprecation", "Server is the address.", "", false},
		{"whole comment", "Deprecated: this structure is deprecated in v1.34.", "this structure is deprecated in v1.34.", true},
		{"second line", "Preferences holds data\nDeprecated: this field is deprecated in v1.34. It is not used.", "this field is deprecated in v1.34. It is not used.", true},
		{"paragraph continues", "Text.\n\nDeprecated: use the\nnew field.\n\nMore text.", "use the new field.", true},
		{"no reason", "Deprecated:", "", true},
		{"word inside a sentence", "This is not Deprecated: really.", "", false},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			got, ok := deprecationReason(test.in)
			if got != test.want || ok != test.wantOK {
				t.Errorf("deprecationReason(%q) = %q, %v, want %q, %v", test.in, got, ok, test.want, test.wantOK)
			}
		})
	}
}

func TestLoadSourceReadsTheClientGoPackage(t *testing.T) {
	src, err := loadSource(testInput(t, "").sourceDir)
	if err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(src.enums["ExecInteractiveMode"], ","); got != "Never,IfAvailable,Always" {
		t.Errorf("ExecInteractiveMode constants = %s, want Never,IfAvailable,Always", got)
	}
	if got := src.fieldDocs["AuthInfo"]["Token"]; got != "Token is the bearer token for authentication to the kubernetes cluster." {
		t.Errorf("AuthInfo.Token comment = %q", got)
	}
	if len(src.typeOrder) == 0 || src.typeOrder[0] != "Config" {
		t.Errorf("type order = %v, want Config first", src.typeOrder)
	}
}

func TestLoadSourceFailsForAFolderWithoutGoFiles(t *testing.T) {
	if _, err := loadSource(t.TempDir()); err == nil || !strings.Contains(err.Error(), "no Go files") {
		t.Errorf("error = %v, want an error about missing Go files", err)
	}
}
