fn main() {
    println!("cargo:rerun-if-changed=ui");
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("Failed to compile Slint UI");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=app.manifest");
        println!("cargo:rerun-if-changed=../../assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("../../assets/icon.ico", "1");
        res.set_manifest_file("app.manifest");
        res.set("ProductName", "MinecraftServerManager");
        res.set("FileDescription", "Minecraft Server Manager");
        res.compile()
            .expect("Failed to embed Windows icon and manifest");
    }
}
