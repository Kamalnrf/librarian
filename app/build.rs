//! On Windows, puts the app's icon into librarian-app.exe.

fn main() {
    println!("cargo::rerun-if-changed=windows/librarian.rc");
    println!("cargo::rerun-if-changed=windows/librarian.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("windows/librarian.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
