package main

import (
	"reflect"
	"strings"
	"testing"
)

func TestOverlayErrorsNameThePath(t *testing.T) {
	tests := []struct {
		name    string
		overlay string
		want    []string
	}{
		{"unknown property", "Cluster.no-such-field:\n  x-kubesmith-widget: text\n", []string{`path "Cluster.no-such-field"`, "no property no-such-field"}},
		{"unknown component", "NoSuchType:\n  x-kubesmith-secret: true\n", []string{`path "NoSuchType"`, "no component NoSuchType"}},
		{"key outside the allowed set", "Cluster.server:\n  description: text\n", []string{`path "Cluster.server"`, "key description (line 2): not allowed"}},
		{"unknown extension", "Cluster.server:\n  x-kubesmith-color: red\n", []string{`path "Cluster.server"`, "key x-kubesmith-color (line 2): unknown extension"}},
		{"required on a property", "Cluster.server:\n  required: [server]\n", []string{`path "Cluster.server"`, "key required (line 2)", "component path"}},
		{"required names no property", "Cluster:\n  required: [nope]\n", []string{`path "Cluster"`, "no property nope"}},
		{"group names no property", "Cluster:\n  x-kubesmith-mutually-exclusive: [[server, nope]]\n", []string{`path "Cluster"`, "no property nope"}},
		{"group with one property", "Cluster:\n  x-kubesmith-mutually-exclusive: [[server]]\n", []string{`path "Cluster"`, "at least two"}},
		{"groups on a property", "Cluster.server:\n  x-kubesmith-mutually-exclusive: [[server, proxy-url]]\n", []string{`path "Cluster.server"`, "component path"}},
		{"unknown widget", "Cluster.server:\n  x-kubesmith-widget: slider\n", []string{`path "Cluster.server"`, "must be one of"}},
		{"widget on a component", "Cluster:\n  x-kubesmith-widget: text\n", []string{`path "Cluster"`, "property path"}},
		{"secret false", "Cluster.server:\n  x-kubesmith-secret: false\n", []string{`path "Cluster.server"`, "YAML boolean true"}},
		{"since without v", "Cluster.server:\n  x-kubesmith-since: 1.26\n", []string{`path "Cluster.server"`, "version"}},
		{"value is not a map", "Cluster.server: text\n", []string{`path "Cluster.server"`, "map of keys"}},
		{"document is not a map", "- Cluster\n", []string{"must be a map"}},

		{"same path two times", "AuthInfo:\n  x-kubesmith-mutually-exclusive: [[token, username]]\nCluster.server:\n  x-kubesmith-widget: text\nAuthInfo:\n  x-kubesmith-mutually-exclusive: [[exec, auth-provider]]\n", []string{`overlay line 5: path "AuthInfo"`, "already at line 1"}},
		{"same key two times", "Cluster.server:\n  x-kubesmith-widget: text\n  x-kubesmith-widget: text\n", []string{`overlay line 3: path "Cluster.server"`, "key x-kubesmith-widget is already at line 2"}},

		{"secret on a component", "AuthInfo:\n  x-kubesmith-secret: true\n", []string{`overlay line 1: path "AuthInfo"`, "key x-kubesmith-secret (line 2)", "property path"}},
		{"since on a component", "Cluster:\n  x-kubesmith-since: v1.18\n", []string{`overlay line 1: path "Cluster"`, "key x-kubesmith-since (line 2)", "property path"}},

		{"bool widget on a string", "Cluster.server:\n  x-kubesmith-widget: bool\n", []string{`path "Cluster.server"`, "widget bool does not fit"}},
		{"enum widget without enum", "ExecConfig.command:\n  x-kubesmith-widget: enum\n", []string{`path "ExecConfig.command"`, "widget enum does not fit"}},
		{"text widget on a boolean", "Cluster.insecure-skip-tls-verify:\n  x-kubesmith-widget: text\n", []string{`path "Cluster.insecure-skip-tls-verify"`, "widget text does not fit"}},
		{"file-or-data widget on an array", "AuthInfo.as-groups:\n  x-kubesmith-widget: file-or-data\n", []string{`path "AuthInfo.as-groups"`, "widget file-or-data does not fit"}},
		{"string-list widget on an array of components", "ExecConfig.env:\n  x-kubesmith-widget: string-list\n", []string{`path "ExecConfig.env"`, "widget string-list does not fit"}},
		{"kv-list widget on an array of strings", "ExecConfig.args:\n  x-kubesmith-widget: kv-list\n", []string{`path "ExecConfig.args"`, "widget kv-list does not fit"}},
		{"kv-list widget on an array of other components", "Config.clusters:\n  x-kubesmith-widget: kv-list\n", []string{`path "Config.clusters"`, "widget kv-list does not fit"}},
		{"widget that is not a string", "Cluster.server:\n  x-kubesmith-widget: [text]\n", []string{`path "Cluster.server"`, "must be one of"}},

		{"secret as quoted yes", "ExecEnvVar.value:\n  x-kubesmith-secret: \"yes\"\n", []string{`path "ExecEnvVar.value"`, "YAML boolean true"}},
		{"secret as plain yes", "ExecEnvVar.value:\n  x-kubesmith-secret: yes\n", []string{`path "ExecEnvVar.value"`, "YAML boolean true"}},
		{"secret as quoted true", "ExecEnvVar.value:\n  x-kubesmith-secret: \"true\"\n", []string{`path "ExecEnvVar.value"`, "YAML boolean true"}},
		{"since as a number", "Cluster.server:\n  x-kubesmith-since: 1\n", []string{`path "Cluster.server"`, "version string"}},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			_, err := generate(testInput(t, test.overlay))
			if err == nil {
				t.Fatal("generate succeeded, want an error")
			}
			for _, part := range test.want {
				if !strings.Contains(err.Error(), part) {
					t.Errorf("error %q does not contain %q", err, part)
				}
			}
		})
	}
}

func TestOverlayReportsEveryWrongPath(t *testing.T) {
	overlay := "Cluster.first-wrong:\n  x-kubesmith-widget: text\nCluster.server:\n  x-kubesmith-widget: text\nAuthInfo.second-wrong:\n  x-kubesmith-widget: text\n"
	_, err := generate(testInput(t, overlay))
	if err == nil {
		t.Fatal("generate succeeded, want an error")
	}
	for _, part := range []string{"overlay line 1: path \"Cluster.first-wrong\"", "overlay line 5: path \"AuthInfo.second-wrong\""} {
		if !strings.Contains(err.Error(), part) {
			t.Errorf("error %q does not contain %q", err, part)
		}
	}
	if strings.Contains(err.Error(), "Cluster.server") {
		t.Errorf("error %q names the correct path Cluster.server", err)
	}
}

func TestOverlayMergesItsKeys(t *testing.T) {
	overlay := `Cluster:
  required: [server]
  x-kubesmith-mutually-exclusive:
    - [certificate-authority, certificate-authority-data]
Cluster.server:
  x-kubesmith-widget: text
  x-kubesmith-since: v1.18
ExecEnvVar.value:
  x-kubesmith-secret: true
`
	document := generateDocument(t, overlay)
	cluster := mapAt(t, componentsOf(t, document), "Cluster")
	checks := []struct {
		path string
		got  any
		want any
	}{
		{"Cluster.required", cluster["required"], []any{"server"}},
		{"Cluster groups", cluster[extensionExclusive], []any{[]any{"certificate-authority", "certificate-authority-data"}}},
		{"Cluster.server widget", propertyOf(t, document, "Cluster", "server")[extensionWidget], "text"},
		{"Cluster.server since", propertyOf(t, document, "Cluster", "server")[extensionSince], "v1.18"},
		{"ExecEnvVar.value secret", propertyOf(t, document, "ExecEnvVar", "value")[extensionSecret], true},
	}
	for _, check := range checks {
		if !reflect.DeepEqual(check.got, check.want) {
			t.Errorf("%s = %v, want %v", check.path, check.got, check.want)
		}
	}
}

func TestEveryWidgetFitsItsPropertyTypes(t *testing.T) {
	overlay := `Cluster.insecure-skip-tls-verify:
  x-kubesmith-widget: bool
ExecConfig.interactiveMode:
  x-kubesmith-widget: enum
Cluster.server:
  x-kubesmith-widget: text
Cluster.certificate-authority-data:
  x-kubesmith-widget: file-or-data
AuthInfo.as-groups:
  x-kubesmith-widget: string-list
AuthProviderConfig.config:
  x-kubesmith-widget: kv-list
AuthInfo.as-user-extra:
  x-kubesmith-widget: kv-list
ExecConfig.env:
  x-kubesmith-widget: kv-list
ExecEnvVar.value:
  x-kubesmith-secret: True
`
	document := generateDocument(t, overlay)
	checks := map[[2]string]string{
		{"Cluster", "insecure-skip-tls-verify"}:   "bool",
		{"ExecConfig", "interactiveMode"}:         "enum",
		{"Cluster", "server"}:                     "text",
		{"Cluster", "certificate-authority-data"}: "file-or-data",
		{"AuthInfo", "as-groups"}:                 "string-list",
		{"AuthProviderConfig", "config"}:          "kv-list",
		{"AuthInfo", "as-user-extra"}:             "kv-list",
		{"ExecConfig", "env"}:                     "kv-list",
	}
	for path, want := range checks {
		if got := propertyOf(t, document, path[0], path[1])[extensionWidget]; got != want {
			t.Errorf("%s.%s widget = %v, want %s", path[0], path[1], got, want)
		}
	}
	if got := propertyOf(t, document, "ExecEnvVar", "value")[extensionSecret]; got != true {
		t.Errorf("ExecEnvVar.value secret = %v, want true for the YAML boolean True", got)
	}
}

func TestStringWidgetsFitEnumProperties(t *testing.T) {
	for _, widget := range []string{"text", "file-or-data"} {
		t.Run(widget, func(t *testing.T) {
			overlay := "ExecConfig.interactiveMode:\n  x-kubesmith-widget: " + widget + "\n"
			property := propertyOf(t, generateDocument(t, overlay), "ExecConfig", "interactiveMode")
			if got := property[extensionWidget]; got != widget {
				t.Fatalf("widget = %v, want %s", got, widget)
			}
			wantEnum := []any{"Never", "IfAvailable", "Always"}
			if got := property["enum"]; !reflect.DeepEqual(got, wantEnum) {
				t.Errorf("enum = %v, want %v", got, wantEnum)
			}
		})
	}
}

func TestEmptyOverlayChangesNothing(t *testing.T) {
	withoutOverlay, err := generate(testInput(t, ""))
	if err != nil {
		t.Fatal(err)
	}
	withComments, err := generate(testInput(t, "# Only a comment.\n"))
	if err != nil {
		t.Fatal(err)
	}
	if string(withoutOverlay) != string(withComments) {
		t.Error("an overlay with only a comment changes the document")
	}
}
