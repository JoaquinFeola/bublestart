fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-light".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("ui/app.slint no compila");

    println!("cargo:rerun-if-changed=ui/bublestart.ico");
    winresource::WindowsResource::new()
        .set_icon("ui/bublestart.ico")
        .set("ProductName", "bublestart")
        .set("FileDescription", "bublestart")
        .compile()
        .expect("no se pudo incluir el icono");
}
