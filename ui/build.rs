fn main() {
    // Chinese is the source language; translations/<lang>/LC_MESSAGES/flclash-ui.po
    // hold the others, keyed by the Chinese text alone (no per-component context).
    let config = slint_build::CompilerConfiguration::new()
        .with_style("material".into())
        .with_bundled_translations("translations")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("app.slint", config).expect("Slint UI compilation failed");
}
