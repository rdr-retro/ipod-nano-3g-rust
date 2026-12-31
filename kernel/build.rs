fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg=-T{dir}/linker.ld");
    println!("cargo:rerun-if-changed=linker.ld");
    // The driver for the internal memory and the MP3 decoder, compiled by build.sh.
    println!("cargo:rustc-link-arg={dir}/target/memory.o");
    println!("cargo:rerun-if-changed=target/memory.o");
    println!("cargo:rustc-link-arg={dir}/target/libwhimory.a");
    println!("cargo:rerun-if-changed=target/libwhimory.a");
    println!("cargo:rustc-link-arg={dir}/target/mad/libmad.a");
    println!("cargo:rerun-if-changed=target/mad/libmad.a");
}
