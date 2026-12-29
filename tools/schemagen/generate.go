package main

// input holds everything that the schema depends on.
type input struct {
	// sourceDir is the folder of the Go source of typesPackage.
	sourceDir string
	// clientGoVersion is the version of the client-go module.
	clientGoVersion string
	// overlay is the content of the overlay file.
	overlay []byte
	// overlayName is the overlay path that the header shows.
	overlayName string
}

// generate builds the schema document from the reflected types, the Go
// source and the overlay. It does no IO other than reading the Go source.
func generate(in input) ([]byte, error) {
	src, err := loadSource(in.sourceDir)
	if err != nil {
		return nil, err
	}
	result, err := reflectComponents(src)
	if err != nil {
		return nil, err
	}
	entries, err := parseOverlay(in.overlay)
	if err != nil {
		return nil, err
	}
	if err := applyOverlay(result, entries); err != nil {
		return nil, err
	}
	return renderDocument(result, documentMeta{clientGoVersion: in.clientGoVersion, overlayName: in.overlayName})
}
