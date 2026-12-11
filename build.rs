fn main() {
    // Embed the app icon in the .exe. Needs `windres` (MinGW) or `rc` (Windows SDK); skipped if neither is found.
    println!("cargo:rerun-if-changed=assets/peekpot.rc");
    println!("cargo:rerun-if-changed=assets/peekpot.ico");
    let _ = embed_resource::compile("assets/peekpot.rc", embed_resource::NONE);
}
