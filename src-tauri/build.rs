fn main() {
    // As traduções (src-tauri/locales/*.yml) são embutidas pelo `rust_i18n::i18n!` em tempo de compilação:
    // sem isto o cargo não recompila quando só um .yml muda.
    println!("cargo:rerun-if-changed=locales");
    // Em release o app pede administrador (manifesto). Em dev (`tauri dev`) não, porque o
    // processo elevado não conseguiria ser iniciado pelo CLI; lá usamos `relaunch_as_admin`.
    // O app.manifest fica só em ASCII e sem `<?xml ?>`: do contrário o Windows recusa abrir o app instalado.
    let mut windows = tauri_build::WindowsAttributes::new();
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        windows = windows.app_manifest(include_str!("app.manifest"));
    }
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to run tauri-build");
}
