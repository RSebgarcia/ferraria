fn main() {
    slint_build::compile("ui/app.slint").expect("ui/app.slint no compila");
    // El icono y lo que muestra Windows en las propiedades del programa (CAE-131)
    println!("cargo:rerun-if-changed=instalador/ferraria.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("instalador/ferraria.ico")
        .set("ProductName", "Ferraria")
        .set("FileDescription", "Ferraria");
    r.compile().expect("no se pudo poner el icono");
}
