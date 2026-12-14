fn main() {
    for flag in ["-nostdlib", "-static", "-no-pie", "-Wl,--build-id=none"] {
        println!("cargo:rustc-link-arg={flag}");
    }
}
