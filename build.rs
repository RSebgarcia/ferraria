fn main() {
    // Los idiomas (CAE-161). Sin contexto: el mismo texto se traduce una sola vez, este donde este
    let con = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("traducciones")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", con).expect("ui/app.slint no compila");
    println!("cargo:rerun-if-changed=traducciones");
    // El icono y lo que muestra Windows en las propiedades del programa (CAE-131)
    println!("cargo:rerun-if-changed=instalador/ferraria.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("instalador/ferraria.ico")
        .set("ProductName", "Ferraria")
        .set("FileDescription", "Ferraria");
    r.compile().expect("no se pudo poner el icono");
}
