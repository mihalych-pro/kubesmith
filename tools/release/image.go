package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"slices"
	"strings"
)

type platform struct{ OS, Architecture string }

func (s service) checkImage(r release, sign bool) error {
	var index struct {
		Manifests []struct {
			Digest   string
			Platform platform
		}
	}
	raw, err := s.run("crane", "manifest", s.image+"@"+r.digest)
	if err != nil {
		return err
	}
	if err := json.Unmarshal(raw, &index); err != nil {
		return err
	}
	expected := map[string]bool{"amd64": true, "arm64": true}
	digests := []string{r.digest}
	for _, m := range index.Manifests {
		arch := m.Platform.Architecture
		if m.Platform.OS != "linux" || !expected[arch] || !digestPattern.MatchString(m.Digest) {
			return errors.New("unexpected image descriptor")
		}
		delete(expected, arch)
		config, err := s.run("crane", "config", s.image+"@"+m.Digest)
		if err != nil {
			return err
		}
		var image struct {
			platform
			Config struct{ Labels map[string]string }
		}
		if err := json.Unmarshal(config, &image); err != nil {
			return err
		}
		labels := image.Config.Labels
		if image.platform != m.Platform || labels["org.opencontainers.image.version"] != r.version || labels["org.opencontainers.image.revision"] != r.revision {
			return fmt.Errorf("incorrect %s image configuration", arch)
		}
		digests = append(digests, m.Digest)
	}
	if len(expected) != 0 {
		return errors.New("incomplete Linux image index")
	}
	for _, digest := range digests {
		claim := []string{"-a", "version=" + r.version, "-a", "revision=" + r.revision, "-a", "manifest=" + r.manifest, "-a", "files=" + r.set, s.image + "@" + digest}
		if sign {
			args := append([]string{"sign"}, s.signing()...)
			if _, err := s.run("cosign", append(args, claim...)...); err != nil {
				return err
			}
		}
		args := append([]string{"verify"}, s.identity(r)...)
		if _, err := s.run("cosign", append(args, claim...)...); err != nil {
			return err
		}
	}
	return nil
}

func (s service) imageTag(tag string) (string, error) {
	tags, err := s.run("crane", "ls", s.image)
	if err != nil {
		return "", err
	}
	if !slices.Contains(strings.Fields(string(tags)), tag) {
		return "", nil
	}
	actual, err := s.run("crane", "digest", s.image+":"+tag)
	if err != nil {
		return "", err
	}
	digest := strings.TrimSpace(string(actual))
	if !digestPattern.MatchString(digest) {
		return "", errors.New("invalid registry digest")
	}
	return digest, nil
}

func (s service) assign(r release, tag string) error {
	if _, err := s.run("crane", "tag", s.image+"@"+r.digest, tag); err != nil {
		return err
	}
	got, err := s.imageTag(tag)
	if err != nil {
		return err
	}
	if got != r.digest {
		return fmt.Errorf("registry did not confirm %s", tag)
	}
	return nil
}

func compareStableVersions(left, right string) int {
	leftParts := strings.Split(left, ".")
	rightParts := strings.Split(right, ".")
	for i := 0; i < 3; i++ {
		var l, r int
		fmt.Sscanf(leftParts[i], "%d", &l)
		fmt.Sscanf(rightParts[i], "%d", &r)
		if l < r {
			return -1
		}
		if l > r {
			return 1
		}
	}
	return 0
}

func (s service) assignImageTag(r release, tag string) error {
	return s.assign(r, tag)
}

func (s service) promoteImage(r release) error {
	if s.tagPrefix == "" {
		return errors.New("missing image tag prefix")
	}
	if err := s.checkImage(r, false); err != nil {
		return err
	}
	if err := s.assignImageTag(r, s.tagPrefix+r.version); err != nil {
		return err
	}
	latest := s.tagPrefix + "latest"
	current, err := s.imageTag(latest)
	if err != nil {
		return err
	}
	if current != "" && current != r.digest {
		tags, err := s.run("crane", "ls", s.image)
		if err != nil {
			return err
		}
		currentVersion := ""
		for _, tag := range strings.Fields(string(tags)) {
			if !strings.HasPrefix(tag, s.tagPrefix) {
				continue
			}
			version := strings.TrimPrefix(tag, s.tagPrefix)
			if !versionPattern.MatchString(version) || strings.Contains(version, "-") {
				continue
			}
			digest, err := s.imageTag(tag)
			if err != nil {
				return err
			}
			if digest == current && (currentVersion == "" || compareStableVersions(version, currentVersion) > 0) {
				currentVersion = version
			}
		}
		if currentVersion == "" {
			if !s.allowUnknownLatest {
				return fmt.Errorf("refusing to overwrite unknown %s", latest)
			}
		}
		if compareStableVersions(currentVersion, r.version) > 0 {
			return fmt.Errorf("refusing to move %s from %s to %s", latest, currentVersion, r.version)
		}
	}
	return s.assignImageTag(r, latest)
}
