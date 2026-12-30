fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/running.ico");
    winresource::WindowsResource::new()
        .set("ProductName", "Nginx Tool")
        .set("FileDescription", "Nginx Tool")
        .set_icon_with_id("assets/app.ico", "101")
        .set_icon_with_id("assets/running.ico", "102")
        .compile()
}
