// the icon and version Windows shows for the .exe
fn main() {
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        winresource::WindowsResource::new().set_icon("assets/icon.ico").set("ProductName", "Kasic").set("FileDescription", "Kasic").compile().expect("windres makes the icon");
    }
}
