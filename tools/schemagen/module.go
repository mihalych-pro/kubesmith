package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"os/exec"
)

// moduleInfo is the part of the `go list -m -json` output that the generator uses.
type moduleInfo struct {
	Path    string
	Version string
	Dir     string
	Replace *moduleInfo
}

// findModule asks the go command for the version and the source folder of a
// module in the build list of the current module.
func findModule(path string) (moduleInfo, error) {
	out, err := exec.Command("go", "list", "-m", "-json", path).Output()
	if err != nil {
		var exitErr *exec.ExitError
		if errors.As(err, &exitErr) {
			return moduleInfo{}, fmt.Errorf("go list -m %s: %w: %s", path, err, exitErr.Stderr)
		}
		return moduleInfo{}, fmt.Errorf("go list -m %s: %w", path, err)
	}
	return parseModule(out)
}

// parseModule reads the JSON output of `go list -m -json` for one module.
// It follows a replacement with a version and rejects a replacement with a
// local folder, because the schema must name a released version.
func parseModule(data []byte) (moduleInfo, error) {
	var info moduleInfo
	if err := json.Unmarshal(data, &info); err != nil {
		return moduleInfo{}, fmt.Errorf("read go list output: %w", err)
	}
	if info.Replace != nil {
		if info.Replace.Version == "" {
			return moduleInfo{}, fmt.Errorf("module %s is replaced by the local folder %s; the schema needs a released version", info.Path, info.Replace.Path)
		}
		info = moduleInfo{Path: info.Path, Version: info.Replace.Version, Dir: info.Replace.Dir}
	}
	if info.Version == "" {
		return moduleInfo{}, fmt.Errorf("module %s has no version", info.Path)
	}
	if info.Dir == "" {
		return moduleInfo{}, fmt.Errorf("module %s %s has no source folder; run go mod download", info.Path, info.Version)
	}
	return info, nil
}
