fn main() {
    // The Cheip OS version: the release workflow writes it into Cargo.toml;
    // a build from the source tree (version 0.0.0 there) takes it from the
    // RELEASE file, so ports built from main show the real version
    let pkg = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let ver = if pkg != "0.0.0" {
        pkg
    } else {
        std::fs::read_to_string("../RELEASE").map(|s| s.trim().to_string()).unwrap_or_else(|_| "0.0.0".into())
    };
    println!("cargo:rustc-env=CHEIP_VERSION={ver}");
    println!("cargo:rerun-if-changed=../RELEASE");
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles)
        // translations/<lang>/LC_MESSAGES/cheip-shell.po, built in; no
        // context per component, so one word is translated once
        .with_bundled_translations("../translations")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    println!("cargo:rerun-if-changed=../translations");
    // the same files for the words the Rust code shows (src/i18n.rs)
    let mut langs = String::from("pub static LANGS: &[(&str, &str, &str)] = &[\n");
    let names = [("it", "Italiano"), ("es", "Español"), ("fr", "Français"), ("de", "Deutsch"), ("pt", "Português"), ("ar", "العربية"), ("ru", "Русский"), ("pl", "Polski"), ("nl", "Nederlands"), ("tr", "Türkçe"), ("hu", "Magyar")];
    let mut dirs: Vec<_> = std::fs::read_dir("../translations").map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    dirs.sort();
    for d in dirs {
        let po = d.join("LC_MESSAGES").join("cheip-shell.po");
        if !po.exists() {
            continue;
        }
        let code = d.file_name().unwrap().to_string_lossy().to_string();
        let name = names.iter().find(|(c, _)| *c == code).map(|(_, n)| n.to_string()).unwrap_or_else(|| code.clone());
        let abs = std::fs::canonicalize(&po).unwrap();
        langs.push_str(&format!("    ({code:?}, {name:?}, include_str!({:?})),\n", abs.to_string_lossy()));
    }
    langs.push_str("];\n");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("langs.rs");
    std::fs::write(out, langs).unwrap();
    slint_build::compile_with_config("ui/main.slint", config).expect("compilazione UI Slint fallita");
}
