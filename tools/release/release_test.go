package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func sample(version string, char string) release {
	return release{version, strings.Repeat("a", 40), "sha256:" + strings.Repeat(char, 64), "sha256:" + strings.Repeat("f", 64), ""}
}

func fixture(t *testing.T, s service, r *release) string {
	t.Helper()
	root := t.TempDir()
	dist, dir := filepath.Join(root, "dist"), filepath.Join(root, "signed")
	for _, name := range payloads {
		path := filepath.Join(dist, name)
		if err := os.MkdirAll(filepath.Dir(path), 0755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(name), 0644); err != nil {
			t.Fatal(err)
		}
		digest, err := fileHash(path)
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path+".sha256", []byte(digest+"  "+filepath.Base(path)+"\n"), 0644); err != nil {
			t.Fatal(err)
		}
	}
	if err := prepare(dist, dir); err != nil {
		t.Fatal(err)
	}
	if err := s.checkFiles(r, dir, true); err != nil {
		t.Fatal(err)
	}
	if err := s.checkFiles(r, dir, false); err != nil {
		t.Fatal(err)
	}
	return dir
}

type registry struct {
	tags    map[string]string
	release release
	broken  string
	writes  int
	signs   int
}

func (reg *registry) run(tool string, args ...string) ([]byte, error) {
	input := args[len(args)-1]
	if tool == "cosign" {
		if args[0] == "sign" {
			reg.signs++
		}
		if args[0] == "sign-blob" {
			return nil, os.WriteFile(args[len(args)-2], []byte("bundle"), 0644)
		}
		if reg.broken != "" && strings.Contains(input, reg.broken) {
			return nil, errors.New("bad signature")
		}
		return nil, nil
	}
	r := reg.release
	switch args[0] {
	case "ls":
		var names []string
		for name := range reg.tags {
			names = append(names, name)
		}
		return []byte(strings.Join(names, "\n")), nil
	case "digest":
		return []byte(reg.tags[input[strings.LastIndex(input, ":")+1:]]), nil
	case "tag":
		reg.tags[input] = strings.Split(args[1], "@")[1]
		reg.writes++
	case "manifest":
		return fmt.Appendf(nil, `{"manifests":[{"digest":"%s","platform":{"os":"linux","architecture":"amd64"}},{"digest":"%s","platform":{"os":"linux","architecture":"arm64"}}]}`, sample("", "c").digest, sample("", "d").digest), nil
	case "config":
		arch := "amd64"
		if strings.HasSuffix(input, "ddd") {
			arch = "arm64"
		}
		return fmt.Appendf(nil, `{"os":"linux","architecture":"%s","config":{"Labels":{"org.opencontainers.image.version":"%s","org.opencontainers.image.revision":"%s"}}}`, arch, r.version, r.revision), nil
	default:
		return nil, errors.New("unexpected command")
	}
	return nil, nil
}

func TestVerification(t *testing.T) {
	r := sample("1.2.3", "1")
	reg := registry{release: r}
	s := service{run: reg.run}
	dir := fixture(t, s, &r)
	if err := s.checkImage(r, true); err != nil {
		t.Fatal(err)
	}
	if reg.signs != 3 {
		t.Fatalf("signed index and both platforms: %d", reg.signs)
	}
	reg.broken = "ddd"
	if s.checkImage(r, false) == nil {
		t.Fatal("missing arm64 signature accepted")
	}
	if err := os.WriteFile(filepath.Join(dir, "kubesmith-gui-windows-arm64.zip.sha256"), []byte("bad"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := s.checkFiles(&r, dir, false); err != nil {
		t.Fatalf("invalid checksum sidecar blocked verification: %v", err)
	}
	if err := os.WriteFile(filepath.Join(dir, sums), []byte("bad"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := s.checkFiles(&r, dir, false); err != nil {
		t.Fatalf("invalid manifest blocked verification: %v", err)
	}
	if _, err := checkSums(dir, true); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(filepath.Join(dir, "kubesmith-gui-windows-arm64.zip")); err != nil {
		t.Fatal(err)
	}
	if s.checkFiles(&r, dir, false) == nil {
		t.Fatal("missing Windows ZIP accepted")
	}
}

type host struct {
	entries         []entry
	objects         map[string][]byte
	links           []asset
	release         release
	fail, pageError bool
}

func (h *host) ServeHTTP(w http.ResponseWriter, q *http.Request) {
	path := q.URL.Path
	output := json.NewEncoder(w)
	switch {
	case strings.HasPrefix(path, "/commits/") || strings.HasPrefix(path, "/repository/tags/"):
		fmt.Fprintf(w, `{"sha":"%s","commit":{"id":"%s"}}`, h.release.revision, h.release.revision)
	case path == "/releases" && q.Method == "GET":
		if q.URL.Query().Get("page") == "2" {
			if h.pageError {
				w.WriteHeader(503)
				return
			}
			output.Encode(h.entries[100:])
		} else {
			output.Encode(h.entries[:min(100, len(h.entries))])
		}
	case path == "/releases" && q.Method == "POST":
		var item struct {
			entry
			Assets struct{ Links []asset }
		}
		if err := json.NewDecoder(q.Body).Decode(&item); err != nil {
			w.WriteHeader(400)
			return
		}
		item.ID = 1
		item.Commit.ID = h.release.revision
		h.links = item.Assets.Links
		h.entries = append(h.entries, item.entry)
		output.Encode(item.entry)
	case path == "/releases/1" && q.Method == "PATCH":
		h.entries[0].Draft = false
		output.Encode(h.entries[0])
	case path == "/releases/1/assets" && q.Method == "GET":
		files := []asset{}
		for name, data := range h.objects {
			digest, _ := hash(strings.NewReader(string(data)))
			files = append(files, asset{Name: name, Digest: "sha256:" + digest})
		}
		output.Encode(files)
	case strings.HasPrefix(path, "/releases/v"):
		output.Encode(map[string]any{"assets": map[string]any{"links": h.links}})
	case path == "/releases/1/assets" || strings.HasPrefix(path, "/packages/generic/"):
		name := q.URL.Query().Get("name")
		if name == "" {
			name = filepath.Base(path)
		}
		data, exists := h.objects[name]
		if q.Method == "GET" {
			if !exists {
				w.WriteHeader(404)
				return
			}
			w.Write(data)
			return
		}
		if exists {
			w.WriteHeader(409)
			return
		}
		if h.fail && len(h.objects) == 3 {
			w.WriteHeader(500)
			return
		}
		h.objects[name], _ = io.ReadAll(q.Body)
		w.WriteHeader(201)
	default:
		w.WriteHeader(400)
	}
}

func setup(t *testing.T, gitlab bool, r release) (service, *host, *registry) {
	h := &host{entries: []entry{}, objects: map[string][]byte{}, release: r}
	server := httptest.NewServer(h)
	t.Cleanup(server.Close)
	reg := &registry{release: r, tags: map[string]string{}}
	return service{gitlab: gitlab, image: "example.invalid/image", run: reg.run, api: &client{server.URL, server.URL, "Authorization", "fictional"}}, h, reg
}

func TestPartialAndRetry(t *testing.T) {
	for _, gl := range []bool{false, true} {
		r := sample("1.2.3-rc.1", "1")
		s, h, reg := setup(t, gl, r)
		dir := fixture(t, s, &r)
		h.fail = true
		if s.publish(r, dir) == nil || reg.writes != 0 || len(h.objects) != 3 {
			t.Fatalf("expected partial upload on gitlab=%t", gl)
		}
		h.fail = false
		first := h.objects[sums]
		h.objects[sums] = []byte("conflict")
		if s.publish(r, dir) == nil || reg.writes != 0 {
			t.Fatal("overwrote a conflicting file")
		}
		h.objects[sums] = first
		if err := s.publish(r, dir); err != nil {
			t.Fatal(err)
		}
		if err := s.publish(r, dir); err != nil {
			t.Fatal(err)
		}
		if len(h.entries) != 1 || len(h.objects) != 50 || reg.writes != 1 || !strings.Contains(h.entries[0].Name, "prerelease") {
			t.Fatal("retry changed release")
		}
		reg.tags[r.version] = sample("", "b").digest
		if s.publish(r, dir) == nil || reg.writes != 1 {
			t.Fatal("overwrote a conflicting version")
		}
		if err := s.promote(r); err != nil || reg.writes != 1 {
			t.Fatal("promoted prerelease")
		}
	}
}

func TestPromotion(t *testing.T) {
	for _, gl := range []bool{false, true} {
		old := sample("1.9.1", "1")
		top := sample("2.0.0", "2")
		s, h, reg := setup(t, gl, top)
		dir := fixture(t, s, &top)
		if err := s.publish(top, dir); err != nil {
			t.Fatal(err)
		}
		complete := h.entries[0]
		h.entries = nil
		reg.writes = 0
		add := func(r release) {
			item := entry{Tag: r.tag(), Name: r.title(), Body: r.body(), Description: r.body(), Prerelease: r.prerelease()}
			item.Commit.ID = r.revision
			h.entries = append(h.entries, item)
			reg.tags[r.version] = r.digest
		}
		add(old)
		h.entries[0].Body = strings.Replace(old.body(), "Kubesmith 1.9.1\n\n", "Kubesmith 1.9.1\n\nFix release checks.\n\n", 1)
		h.entries[0].Description = h.entries[0].Body
		for i := range 99 {
			add(sample(fmt.Sprintf("3.0.0-rc.%d", i), "3"))
		}
		h.entries = append(h.entries, complete)
		h.pageError = true
		if s.promote(old) == nil || reg.writes != 0 {
			t.Fatal("promoted after a failed page")
		}
		h.pageError = false
		reg.broken = "ddd"
		if s.promote(old) == nil || reg.writes != 0 {
			t.Fatal("promoted without platform verification")
		}
		reg.broken = ""
		if err := s.promote(old); err != nil {
			t.Fatal(err)
		}
		if reg.tags["latest"] != top.digest {
			t.Fatal("selected delayed patch")
		}
		if err := s.promote(old); err != nil || reg.writes != 1 {
			t.Fatal("repeat changed latest", err)
		}
		reg.tags["latest"] = sample("", "9").digest
		if s.promote(top) == nil || reg.writes != 1 {
			t.Fatal("overwrote unknown latest")
		}
	}
}

func TestBrowserImagePromotion(t *testing.T) {
	old := sample("1.9.1", "1")
	top := sample("2.0.0", "2")
	reg := registry{release: top, tags: map[string]string{
		"browser-only-latest": old.digest,
		"browser-only-1.9.1":  old.digest,
		"browser-only-2.0.0":  top.digest,
	}}
	s := service{run: reg.run, image: "registry.example/kubesmith", tagPrefix: "browser-only-"}
	if err := s.promoteImage(top); err != nil {
		t.Fatal(err)
	}
	if reg.tags["browser-only-latest"] != top.digest {
		t.Fatal("did not advance browser-only-latest")
	}
	reg.tags["browser-only-latest"] = top.digest
	reg.release = old
	if err := s.promoteImage(old); err == nil || reg.tags["browser-only-latest"] != top.digest {
		t.Fatal("allowed browser-only-latest rollback")
	}
	reg.release = top
	reg.tags["browser-only-latest"] = sample("9.9.9", "9").digest
	if err := s.promoteImage(top); err == nil {
		t.Fatal("overwrote unknown browser-only-latest")
	}
	s.allowUnknownLatest = true
	if err := s.promoteImage(top); err != nil {
		t.Fatal(err)
	}
	if reg.tags["browser-only-latest"] != top.digest {
		t.Fatal("did not initialize unknown browser-only-latest")
	}
}

func TestAdmission(t *testing.T) {
	if !newer("1.10.0", "1.9.9") || newer("2.0.0", "2.0.0") || !newer("10.0.0", "2.1.1") {
		t.Fatal("version order")
	}
	for _, v := range []string{"01.0.0", "1.0", "1.0.0+build", "1.2.3-00", "latest", "v2.0.0", "1.0.0-rc..1"} {
		if sample(v, "1").valid() {
			t.Fatal(v)
		}
	}
	t.Setenv("KUBESMITH_SIGNING_ENABLED", "")
	if _, err := configure("gitlab", sample("1.0.0", "1")); err == nil {
		t.Fatal("accepted unconfigured signer")
	}
}

func TestGitHubWorkflowIdentity(t *testing.T) {
	r := sample("1.0.0", "1")
	t.Setenv("GITHUB_REPOSITORY", githubProject)
	t.Setenv("GITHUB_REF", "refs/tags/"+r.tag())
	t.Setenv("GITHUB_SHA", r.revision)
	t.Setenv("GITHUB_REF_PROTECTED", "true")

	s, err := configure("github", r, "", "browser-only-", "browser-only-image.yml")
	if err != nil {
		t.Fatal(err)
	}
	want := "https://github.com/" + githubProject + "/.github/workflows/browser-only-image.yml@refs/tags/" + r.tag()
	identity := s.identity(r)
	if len(identity) < 2 || identity[1] != want {
		t.Fatalf("workflow identity = %v, want %s", identity, want)
	}
}

func TestIncompletePromotion(t *testing.T) {
	for _, gl := range []bool{false, true} {
		r := sample("2.0.0", "2")
		s, h, reg := setup(t, gl, r)
		dir := fixture(t, s, &r)
		if err := s.publish(r, dir); err != nil {
			t.Fatal(err)
		}
		if gl {
			h.links = h.links[:49]
		} else {
			delete(h.objects, sums)
		}
		if err := s.publish(r, dir); err == nil {
			t.Fatal("partial release not detected")
		} else {
			t.Logf("gitlab=%t publish: %s", gl, err)
		}
		old := sample("1.9.1", "1")
		item := entry{Tag: old.tag(), Name: old.title(), Body: old.body(), Description: old.body()}
		item.Commit.ID = old.revision
		h.entries = append(h.entries, item)
		reg.tags[old.version] = old.digest
		reg.tags["latest"] = old.digest
		if err := s.promote(old); err == nil || reg.tags["latest"] != old.digest {
			t.Errorf("gitlab=%t promoted incomplete 2.0.0: %s", gl, reg.tags["latest"])
		}
	}
}
