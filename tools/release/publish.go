package main

import (
	"errors"
	"fmt"
	"path/filepath"
	"strings"
)

func (r release) title() string {
	if r.prerelease() {
		return r.tag() + " (prerelease)"
	}
	return r.tag()
}

func (r release) body() string {
	return fmt.Sprintf("Kubesmith %s\n\nRevision %s\n\nImage %s\n\nSHA256SUMS %s", r.version, r.revision, r.digest, r.manifest)
}

func parseReleaseBody(body, version string) (release, bool) {
	prefix := fmt.Sprintf("Kubesmith %s\n\n", version)
	rest, ok := strings.CutPrefix(strings.TrimSuffix(body, "\n"), prefix)
	if !ok {
		return release{}, false
	}
	parts := strings.Split(rest, "\n\n")
	if len(parts) == 4 {
		parts = parts[1:]
	} else if len(parts) != 3 {
		return release{}, false
	}
	r := release{version: version}
	metadata := strings.Join(parts, "\n\n")
	if _, err := fmt.Sscanf(metadata, "Revision %s\n\nImage %s\n\nSHA256SUMS %s", &r.revision, &r.digest, &r.manifest); err != nil {
		return release{}, false
	}
	if !r.valid() || !digestPattern.MatchString(r.manifest) {
		return release{}, false
	}
	return r, true
}

func (s service) matchesReleaseIdentity(item entry, r release) bool {
	if item.Tag != r.tag() || item.Name != r.title() {
		return false
	}
	if s.gitlab {
		return item.Commit.ID == r.revision
	}
	return item.Prerelease == r.prerelease()
}

func (s service) matches(item entry, r release) bool {
	if !s.matchesReleaseIdentity(item, r) || item.Body != r.body() {
		return false
	}
	return true
}

func (s service) githubAssets(id int64, dir string, fill bool) error {
	path := fmt.Sprintf("/releases/%d/assets", id)
	var assets []asset
	if err := s.api.json("GET", path+"?per_page=100", nil, &assets); err != nil {
		return err
	}
	present := map[string]string{}
	for _, a := range assets {
		if _, ok := present[a.Name]; ok {
			return fmt.Errorf("duplicate asset %s", a.Name)
		}
		present[a.Name] = a.Digest
	}
	var pending []string
	for _, name := range inventory(true) {
		actual, found := present[name]
		if !found && fill {
			pending = append(pending, name)
			continue
		}
		want, err := fileHash(filepath.Join(dir, name))
		if err != nil {
			return err
		}
		if actual != "sha256:"+want {
			return fmt.Errorf("missing or conflicting asset %s", name)
		}
		delete(present, name)
	}
	if len(present) != 0 {
		return errors.New("unexpected release assets")
	}
	for _, name := range pending {
		if err := s.api.upload("POST", s.api.uploads+path+"?name="+name, filepath.Join(dir, name)); err != nil {
			return err
		}
	}
	if len(pending) > 0 {
		return s.githubAssets(id, dir, false)
	}
	return nil
}

func (s service) gitlabFiles(r release, dir string, fill bool) ([]asset, error) {
	var links []asset
	for _, name := range inventory(true) {
		url := s.api.base + "/packages/generic/kubesmith/" + r.version + "/" + name
		path := filepath.Join(dir, name)
		data, err := s.api.request("GET", url, "", nil)
		if errors.Is(err, missing) && fill {
			if err := s.api.upload("PUT", url, path); err != nil {
				return nil, err
			}
			data, err = s.api.request("GET", url, "", nil)
		}
		if err != nil {
			return nil, err
		}
		got, err := hash(data)
		data.Close()
		if err != nil {
			return nil, err
		}
		want, err := fileHash(path)
		if err != nil {
			return nil, err
		}
		if got != want {
			return nil, fmt.Errorf("conflicting package file %s", name)
		}
		links = append(links, asset{Name: name, URL: url})
	}
	return links, nil
}

func (s service) checkLinks(r release, links []asset) error {
	var info struct{ Assets struct{ Links []asset } }
	if err := s.api.json("GET", "/releases/"+r.tag(), nil, &info); err != nil {
		return err
	}
	expected := map[string]string{}
	for _, link := range links {
		expected[link.Name] = link.URL
	}
	for _, link := range info.Assets.Links {
		if link.URL == "" || expected[link.Name] != link.URL {
			return fmt.Errorf("unexpected link %s", link.Name)
		}
		delete(expected, link.Name)
	}
	if len(expected) != 0 {
		return errors.New("incomplete GitLab release links")
	}
	return nil
}

func (s service) publish(r release, dir string) error {
	if err := s.checkTag(r); err != nil {
		return err
	}
	entries, err := s.entries()
	if err != nil {
		return err
	}
	item, exists := entries[r.tag()]
	if exists && !s.matches(item, r) {
		return errors.New("release identity conflict")
	}
	current, err := s.imageTag(r.version)
	if err != nil {
		return err
	}
	if current != "" && current != r.digest {
		return errors.New("version image conflict")
	}
	var links []asset
	if s.gitlab {
		links, err = s.gitlabFiles(r, dir, !exists)
		if err != nil {
			return err
		}
		if exists {
			if err := s.checkLinks(r, links); err != nil {
				return err
			}
		}
	} else {
		if !exists {
			draft := map[string]any{"tag_name": r.tag(), "target_commitish": r.revision, "name": r.title(), "body": r.body(), "draft": true, "prerelease": r.prerelease()}
			if err := s.api.json("POST", "/releases", draft, &item); err != nil {
				return err
			}
			if !item.Draft || !s.matches(item, r) {
				return errors.New("unexpected GitHub draft")
			}
		}
		if err := s.githubAssets(item.ID, dir, item.Draft); err != nil {
			return err
		}
	}
	if current == "" {
		if err := s.assign(r, r.version); err != nil {
			return err
		}
	}
	if s.gitlab && !exists {
		payload := map[string]any{"name": r.title(), "tag_name": r.tag(), "description": r.body(), "assets": map[string]any{"links": links}}
		if err := s.api.json("POST", "/releases", payload, &item); err != nil {
			return err
		}
		item.Body = item.Description
		if err := s.checkLinks(r, links); err != nil {
			return err
		}
	} else if item.Draft {
		if err := s.api.json("PATCH", fmt.Sprintf("/releases/%d", item.ID), map[string]any{"draft": false, "make_latest": "false"}, &item); err != nil {
			return err
		}
	}
	if item.Draft || !s.matches(item, r) {
		return errors.New("release not confirmed")
	}
	return nil
}

// Numeric components have no leading zeros. Compare lengths before digits.
func newer(a, b string) bool {
	if b == "" {
		return true
	}
	right := strings.Split(b, ".")
	for i, n := range strings.Split(a, ".") {
		if len(n) != len(right[i]) {
			return len(n) > len(right[i])
		}
		if n != right[i] {
			return n > right[i]
		}
	}
	return false
}

func (s service) promote(trigger release) error {
	if trigger.prerelease() {
		return nil
	}
	entries, err := s.entries()
	if err != nil {
		return err
	}
	var winner release
	published := map[string]bool{}
	for tag, item := range entries {
		version, ok := strings.CutPrefix(tag, "v")
		if !ok || item.Draft || !versionPattern.MatchString(version) || strings.Contains(version, "-") {
			continue
		}
		r, ok := parseReleaseBody(item.Body, version)
		if !ok || !s.matchesReleaseIdentity(item, r) {
			return fmt.Errorf("unconfirmed release %s", tag)
		}
		if version == trigger.version && (r.revision != trigger.revision || r.digest != trigger.digest) {
			return errors.New("trigger release conflict")
		}
		published[r.digest] = true
		if newer(version, winner.version) {
			winner = r
		}
	}
	if !published[trigger.digest] {
		return errors.New("trigger release is not visible")
	}
	if err := s.checkTag(winner); err != nil {
		return err
	}
	version, err := s.imageTag(winner.version)
	if err != nil {
		return err
	}
	if version != winner.digest {
		return errors.New("release and image digest differ")
	}
	winner.set, err = s.remoteDigest(winner, entries[winner.tag()].ID)
	if err != nil {
		return err
	}
	if err := s.checkImage(winner, false); err != nil {
		return err
	}
	current, err := s.imageTag("latest")
	if err != nil {
		return err
	}
	if current == winner.digest {
		return nil
	}
	if current != "" && !published[current] {
		return errors.New("latest has no matching published release")
	}
	return s.assign(winner, "latest")
}
