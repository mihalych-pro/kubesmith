// Command release checks and publishes one service's release.
package main

import (
	"errors"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"regexp"
	"strings"
)

const githubProject = "mihalych-pro/kubesmith"

var (
	versionPattern  = regexp.MustCompile(`^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)(\.(0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*)?$`)
	digestPattern   = regexp.MustCompile(`^sha256:[0-9a-f]{64}$`)
	revisionPattern = regexp.MustCompile(`^[0-9a-f]{40}$`)
)

type release struct {
	version, revision, digest, manifest, set string
}

func (r release) valid() bool {
	return versionPattern.MatchString(r.version) && len(r.version) <= 128 && revisionPattern.MatchString(r.revision) && digestPattern.MatchString(r.digest)
}

func (r release) prerelease() bool { return strings.Contains(r.version, "-") }
func (r release) tag() string      { return "v" + r.version }

type command func(string, ...string) ([]byte, error)

func execute(name string, args ...string) ([]byte, error) {
	cmd := exec.Command(name, args...)
	cmd.Stderr = os.Stderr
	out, err := cmd.Output()
	if err != nil {
		return nil, fmt.Errorf("%s %s: %w", name, args[0], err)
	}
	return out, nil
}

type service struct {
	gitlab                  bool
	image, issuer, workflow string
	tagPrefix               string
	allowUnknownLatest      bool
	run                     command
	api                     *client
}

func configure(provider string, r release, overrides ...string) (service, error) {
	imageOverride, tagPrefix, workflowFile := "", "", "tag.yml"
	if len(overrides) > 0 {
		imageOverride = overrides[0]
	}
	if len(overrides) > 1 {
		tagPrefix = overrides[1]
	}
	if len(overrides) > 2 && overrides[2] != "" {
		workflowFile = overrides[2]
	}
	var s service
	s.run = execute
	switch provider {
	case "github":
		if os.Getenv("GITHUB_REPOSITORY") != githubProject || os.Getenv("GITHUB_REF") != "refs/tags/"+r.tag() || os.Getenv("GITHUB_SHA") != r.revision || os.Getenv("GITHUB_REF_PROTECTED") != "true" {
			return s, errors.New("expected a protected GitHub project tag")
		}
		s.image = "ghcr.io/" + githubProject
		if imageOverride != "" {
			s.image = imageOverride
		}
		s.issuer = "https://token.actions.githubusercontent.com"
		s.workflow = "https://github.com/" + githubProject + "/.github/workflows/" + workflowFile
		s.api = githubClient()
		s.tagPrefix = tagPrefix
	case "gitlab":
		project := os.Getenv("KUBESMITH_SIGNING_PROJECT")
		s.issuer = os.Getenv("KUBESMITH_SIGNING_ISSUER")
		s.image = os.Getenv("CI_REGISTRY_IMAGE")
		if imageOverride != "" {
			s.image = imageOverride
		}
		if !strings.HasPrefix(s.issuer, "https://") || s.issuer != os.Getenv("CI_SERVER_URL") || !strings.HasPrefix(project, s.issuer+"/") || project != os.Getenv("CI_PROJECT_URL") || s.image == "" || os.Getenv("CI_COMMIT_REF_PROTECTED") != "true" || os.Getenv("CI_COMMIT_TAG") != r.tag() || os.Getenv("CI_COMMIT_SHA") != r.revision || os.Getenv("KUBESMITH_SIGNING_ENABLED") != "true" || os.Getenv("TRUSTED_ROOT") == "" {
			return s, errors.New("unconfirmed GitLab signing project, issuer or protected tag")
		}
		s.gitlab = true
		s.workflow = project + "//.gitlab-ci.yml"
		s.api = gitlabClient()
		s.tagPrefix = tagPrefix
	default:
		return s, errors.New("expected github or gitlab")
	}
	return s, nil
}

func run() error {
	var r release
	provider := flag.String("provider", "", "github or gitlab")
	flag.StringVar(&r.version, "version", "", "release version without v")
	flag.StringVar(&r.revision, "revision", "", "source commit")
	flag.StringVar(&r.digest, "digest", "", "verified OCI index digest")
	dist := flag.String("dist", "dist", "matrix output root")
	files := flag.String("files", "signed", "flat signed release directory")
	image := flag.String("image", "", "OCI image repository override")
	tagPrefix := flag.String("tag-prefix", "", "OCI tag prefix")
	workflowFile := flag.String("workflow-file", "tag.yml", "GitHub Actions workflow file used for Cosign identity")
	allowUnknownLatest := flag.Bool("allow-unknown-latest", false, "allow replacing an unrecognized latest image tag")
	flag.Parse()
	if flag.NArg() != 1 || !r.valid() {
		return errors.New("supply version, revision, digest and one operation: sign, verify, publish or promote")
	}
	s, err := configure(*provider, r, *image, *tagPrefix, *workflowFile)
	if err != nil {
		return err
	}
	s.allowUnknownLatest = *allowUnknownLatest
	op := flag.Arg(0)
	switch op {
	case "promote":
		return s.promote(r)
	case "image-sign":
		if s.gitlab && (os.Getenv("SIGNING_CONFIG") == "" || os.Getenv("SIGSTORE_ID_TOKEN") == "") {
			return errors.New("missing GitLab signing configuration")
		}
		return s.checkImage(r, true)
	case "image-publish":
		if err := s.checkImage(r, false); err != nil {
			return err
		}
		return s.assignImageTag(r, s.tagPrefix+r.version)
	case "image-promote":
		return s.promoteImage(r)
	case "sign":
		if s.gitlab && (os.Getenv("SIGNING_CONFIG") == "" || os.Getenv("SIGSTORE_ID_TOKEN") == "") {
			return errors.New("missing GitLab signing configuration")
		}
		if err := prepare(*dist, *files); err != nil {
			return err
		}
	case "verify", "publish":
	default:
		return errors.New("unknown release operation")
	}
	if err := s.checkFiles(&r, *files, op == "sign"); err != nil {
		return err
	}
	if err := s.checkImage(r, op == "sign"); err != nil {
		return err
	}
	if op == "publish" {
		return s.publish(r, *files)
	}
	return nil
}

func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, "Release incomplete. Preserve the verified image digest and signed artifacts for retry.", err)
		os.Exit(1)
	}
}
