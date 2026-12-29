package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"io"
	"os"
	"path/filepath"
)

const sums = "SHA256SUMS"

// Keep the manifest order the same as task release-checksums.
var payloads = []string{
	"linux/amd64/kubesmith-tui-linux-amd64.tar.gz",
	"linux/amd64/kubesmith-gui-linux-amd64.tar.gz",
	"linux/arm64/kubesmith-tui-linux-arm64.tar.gz",
	"linux/arm64/kubesmith-gui-linux-arm64.tar.gz",
	"macos/amd64/kubesmith-tui-macos-amd64.tar.gz",
	"macos/amd64/kubesmith-gui-macos-amd64.dmg",
	"macos/arm64/kubesmith-tui-macos-arm64.tar.gz",
	"macos/arm64/kubesmith-gui-macos-arm64.dmg",
	"windows/amd64/kubesmith-tui-windows-amd64.zip",
	"windows/amd64/kubesmith-gui-windows-amd64.zip",
	"windows/arm64/kubesmith-tui-windows-arm64.zip",
	"windows/arm64/kubesmith-gui-windows-arm64.zip",
}

func inventory(bundles bool) []string {
	files := []string{sums}
	for _, path := range payloads {
		name := filepath.Base(path)
		files = append(files, name, name+".sha256")
	}
	if bundles {
		for _, name := range files {
			files = append(files, name+".sigstore.json")
		}
	}
	return files
}

func hash(reader io.Reader) (string, error) {
	h := sha256.New()
	if _, err := io.Copy(h, reader); err != nil {
		return "", err
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

func fileHash(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	return hash(f)
}

func exactFiles(dir string, names []string) error {
	expected := make(map[string]bool)
	for _, n := range names {
		expected[n] = true
	}
	err := filepath.WalkDir(dir, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(dir, path)
		if err != nil {
			return err
		}
		info, err := d.Info()
		if err != nil {
			return err
		}
		if !expected[rel] || !info.Mode().IsRegular() || info.Size() == 0 {
			return fmt.Errorf("unexpected or empty file %s", rel)
		}
		delete(expected, rel)
		return nil
	})
	if err != nil {
		return err
	}
	for missing := range expected {
		return fmt.Errorf("missing %s", missing)
	}
	return nil
}

func prepare(dist, dir string) error {
	var names []string
	for _, path := range payloads {
		names = append(names, path, path+".sha256")
	}
	if err := exactFiles(dist, names); err != nil {
		return err
	}
	if err := os.Mkdir(dir, 0755); err != nil {
		return err
	}
	for _, path := range names {
		data, err := os.ReadFile(filepath.Join(dist, path))
		if err != nil {
			return err
		}
		if err := os.WriteFile(filepath.Join(dir, filepath.Base(path)), data, 0644); err != nil {
			return err
		}
	}
	return nil
}

func checkSums(dir string, create bool) (string, error) {
	var manifest bytes.Buffer
	for _, path := range payloads {
		name := filepath.Base(path)
		file := filepath.Join(dir, name)
		sum, err := fileHash(file)
		if err != nil {
			return "", err
		}
		line := sum + "  " + name + "\n"
		actual, err := os.ReadFile(file + ".sha256")
		if err != nil || string(actual) != line {
			return "", fmt.Errorf("invalid checksum for %s", name)
		}
		manifest.WriteString(line)
	}
	path := filepath.Join(dir, sums)
	if create {
		if err := os.WriteFile(path, manifest.Bytes(), 0644); err != nil {
			return "", err
		}
	}
	actual, err := os.ReadFile(path)
	if err != nil || !bytes.Equal(actual, manifest.Bytes()) {
		return "", fmt.Errorf("invalid %s", sums)
	}
	return fileHash(path)
}

func (s service) identity(r release) []string {
	args := []string{"--certificate-identity", s.workflow + "@refs/tags/" + r.tag(), "--certificate-oidc-issuer", s.issuer}
	if s.gitlab {
		args = append(args, "--trusted-root", os.Getenv("TRUSTED_ROOT"))
	} else {
		args = append(args, "--certificate-github-workflow-sha", r.revision)
	}
	return args
}

func (s service) signing() []string {
	args := []string{"--yes"}
	if s.gitlab {
		args = append(args, "--signing-config", os.Getenv("SIGNING_CONFIG"), "--trusted-root", os.Getenv("TRUSTED_ROOT"))
	}
	return args
}

func (s service) checkFiles(r *release, dir string, sign bool) error {
	digest, err := checkSums(dir, sign)
	if err != nil {
		return err
	}
	r.manifest = "sha256:" + digest
	if err := exactFiles(dir, inventory(!sign)); err != nil {
		return err
	}
	for _, name := range inventory(false) {
		file := filepath.Join(dir, name)
		bundle := file + ".sigstore.json"
		if sign {
			args := append([]string{"sign-blob"}, s.signing()...)
			if _, err := s.run("cosign", append(args, "--bundle", bundle, file)...); err != nil {
				return err
			}
		}
		args := append([]string{"verify-blob", "--bundle", bundle}, s.identity(*r)...)
		if _, err := s.run("cosign", append(args, file)...); err != nil {
			return fmt.Errorf("signature for %s: %w", name, err)
		}
	}
	if err := exactFiles(dir, inventory(true)); err != nil {
		return err
	}
	digests := map[string]string{}
	for _, name := range inventory(true) {
		d, err := fileHash(filepath.Join(dir, name))
		if err != nil {
			return err
		}
		digests[name] = "sha256:" + d
	}
	r.set, err = setDigest(digests)
	return err
}

// Bind all 50 files to the signed image, including the signature bundles.
func setDigest(digests map[string]string) (string, error) {
	var lines bytes.Buffer
	if len(digests) != len(inventory(true)) {
		return "", fmt.Errorf("incomplete release inventory")
	}
	for _, name := range inventory(true) {
		d := digests[name]
		if !digestPattern.MatchString(d) {
			return "", fmt.Errorf("invalid digest for %s", name)
		}
		fmt.Fprintln(&lines, d, name)
	}
	digest, err := hash(&lines)
	return "sha256:" + digest, err
}

func (s service) remoteDigest(r release, id int64) (string, error) {
	digests := map[string]string{}
	if s.gitlab {
		var links []asset
		for _, name := range inventory(true) {
			links = append(links, asset{Name: name, URL: s.api.base + "/packages/generic/kubesmith/" + r.version + "/" + name})
		}
		if err := s.checkLinks(r, links); err != nil {
			return "", err
		}
		for _, link := range links {
			data, err := s.api.request("GET", link.URL, "", nil)
			if err != nil {
				return "", err
			}
			got, err := hash(data)
			data.Close()
			if err != nil {
				return "", err
			}
			digests[link.Name] = "sha256:" + got
		}
	} else {
		var assets []asset
		if err := s.api.json("GET", fmt.Sprintf("/releases/%d/assets?per_page=100", id), nil, &assets); err != nil {
			return "", err
		}
		for _, a := range assets {
			if _, exists := digests[a.Name]; exists {
				return "", fmt.Errorf("duplicate asset %s", a.Name)
			}
			digests[a.Name] = a.Digest
		}
	}
	return setDigest(digests)
}
