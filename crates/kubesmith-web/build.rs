//! Build script of `kubesmith-web`.

fn main() {
    // Run the build again when the built frontend changes, so that the embed gets the new files.
    println!("cargo::rerun-if-changed=../../gui/dist");
}
