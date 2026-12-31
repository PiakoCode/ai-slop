fn main() {
    // The portable release ships the AVIF decoder beside the executable.
    println!("cargo:rustc-link-arg-bin=cbz-reader=-Wl,-rpath,$ORIGIN/lib");
}
