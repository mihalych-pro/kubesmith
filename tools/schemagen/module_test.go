package main

import (
	"strings"
	"testing"
)

func TestParseModule(t *testing.T) {
	tests := []struct {
		name    string
		in      string
		want    moduleInfo
		wantErr string
	}{
		{
			name: "released module",
			in:   `{"Path": "k8s.io/client-go", "Version": "v0.38.0", "Dir": "/cache/k8s.io/client-go@v0.38.0"}`,
			want: moduleInfo{Path: "k8s.io/client-go", Version: "v0.38.0", Dir: "/cache/k8s.io/client-go@v0.38.0"},
		},
		{
			name: "replaced by another version",
			in:   `{"Path": "k8s.io/client-go", "Version": "v0.38.0", "Replace": {"Path": "example.com/fork", "Version": "v0.37.4", "Dir": "/cache/fork@v0.37.4"}}`,
			want: moduleInfo{Path: "k8s.io/client-go", Version: "v0.37.4", Dir: "/cache/fork@v0.37.4"},
		},
		{
			name:    "replaced by a local folder",
			in:      `{"Path": "k8s.io/client-go", "Version": "v0.38.0", "Replace": {"Path": "../client-go", "Dir": "/src/client-go"}}`,
			wantErr: "local folder ../client-go",
		},
		{
			name:    "not downloaded",
			in:      `{"Path": "k8s.io/client-go", "Version": "v0.38.0"}`,
			wantErr: "no source folder",
		},
		{
			name:    "no version",
			in:      `{"Path": "k8s.io/client-go", "Dir": "/src"}`,
			wantErr: "no version",
		},
		{
			name:    "not JSON",
			in:      `go: module k8s.io/client-go: not a known dependency`,
			wantErr: "read go list output",
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			got, err := parseModule([]byte(test.in))
			if test.wantErr != "" {
				if err == nil || !strings.Contains(err.Error(), test.wantErr) {
					t.Fatalf("error = %v, want one that contains %q", err, test.wantErr)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			if got.Path != test.want.Path || got.Version != test.want.Version || got.Dir != test.want.Dir || got.Replace != nil {
				t.Errorf("parseModule = %+v, want %+v", got, test.want)
			}
		})
	}
}
