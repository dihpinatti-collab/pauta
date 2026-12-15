fn main() {
    // Sem isto, trocar o ícone não refaz o executável: ele sai com o ícone antigo.
    println!("cargo:rerun-if-changed=icons/icon.ico");
    #[cfg(feature = "desktop")]
    tauri_build::build();
}
