// Command schemagen writes the OpenAPI 3.1 schema of a kubeconfig file from
// the Go types of k8s.io/client-go/tools/clientcmd/api/v1 and an overlay.
//
// Usage:
//
//	go -C tools/schemagen run . -overlay ../../schema/overlay.yaml -output ../../schema/kubeconfig.openapi.yaml
package main

import (
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"path/filepath"
)

func main() {
	if err := run(os.Args[1:], os.Stderr); err != nil {
		fmt.Fprintln(os.Stderr, "schemagen:", err)
		os.Exit(1)
	}
}

// run reads the flags, generates the schema and writes it. It writes no file
// when an error occurs.
func run(args []string, usage io.Writer) error {
	flags := flag.NewFlagSet("schemagen", flag.ContinueOnError)
	flags.SetOutput(usage)
	mode := flags.String("mode", "generate", "operation: generate, drift or help-check")
	overlayPath := flags.String("overlay", "", "path of the overlay YAML file (required for generate and drift)")
	outputPath := flags.String("output", "", "path of the schema file to write (required for generate)")
	schemaPath := flags.String("schema", "", "path of the committed schema (required for drift and help modes)")
	helpDir := flags.String("help-dir", "", "directory with en.yaml, ru.yaml, es.yaml, de.yaml and zh.yaml")
	if err := flags.Parse(args); err != nil {
		return err
	}
	switch *mode {
	case "generate":
		if *overlayPath == "" || *outputPath == "" {
			return errors.New("the flags -overlay and -output are required")
		}
		data, _, err := generateForPaths(*overlayPath, *outputPath)
		if err != nil {
			return err
		}
		return writeFileAtomic(*outputPath, data)
	case "drift":
		if *overlayPath == "" || *schemaPath == "" {
			return errors.New("the flags -overlay and -schema are required for drift")
		}
		report, drift, err := driftReport(*overlayPath, *schemaPath)
		if err != nil {
			return err
		}
		if _, err := io.WriteString(usage, report); err != nil {
			return err
		}
		if drift {
			return errors.New("schema drift")
		}
		return nil
	case "help-check":
		if *schemaPath == "" || *helpDir == "" {
			return errors.New("the flags -schema and -help-dir are required for help-check")
		}
		report, missing, err := helpReport(*schemaPath, *helpDir)
		if err != nil {
			return err
		}
		if _, err := io.WriteString(usage, report); err != nil {
			return err
		}
		if len(missing) > 0 {
			return errors.New("schema help is incomplete")
		}
		return nil
	default:
		return fmt.Errorf("unknown mode %q", *mode)
	}
}

// relativeName returns the path of target relative to the folder of output,
// with forward slashes, so that the header does not depend on the working folder.
func relativeName(output, target string) (string, error) {
	outputDir, err := filepath.Abs(filepath.Dir(output))
	if err != nil {
		return "", err
	}
	absoluteTarget, err := filepath.Abs(target)
	if err != nil {
		return "", err
	}
	name, err := filepath.Rel(outputDir, absoluteTarget)
	if err != nil {
		return "", err
	}
	return filepath.ToSlash(name), nil
}

// writeFileAtomic writes data to a temporary file next to path and renames it
// to path, so that path never holds a partial file.
func writeFileAtomic(path string, data []byte) (err error) {
	file, err := os.CreateTemp(filepath.Dir(path), "."+filepath.Base(path)+".*.tmp")
	if err != nil {
		return err
	}
	defer func() {
		if err != nil {
			_ = os.Remove(file.Name())
		}
	}()
	if _, err = file.Write(data); err != nil {
		_ = file.Close()
		return err
	}
	if err = file.Chmod(0o644); err != nil {
		_ = file.Close()
		return err
	}
	if err = file.Close(); err != nil {
		return err
	}
	return os.Rename(file.Name(), path)
}
