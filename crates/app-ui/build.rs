use std::env;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon_webp = manifest_dir.join("..").join("..").join("Icon.webp");
    println!("cargo:rerun-if-changed={}", icon_webp.display());

    #[cfg(target_os = "windows")]
    {
        if icon_webp.exists() {
            let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
            let ico_path = out_dir.join("app.ico");

            let img = image::open(&icon_webp).expect("failed to open Icon.webp");
            let resized = img.resize_exact(256, 256, image::imageops::FilterType::Lanczos3);
            resized
                .save_with_format(&ico_path, image::ImageFormat::Ico)
                .expect("failed to save app.ico");

            let rc_path = out_dir.join("app.rc");
            let ico_escaped = ico_path.to_string_lossy().replace('\\', "\\\\");
            std::fs::write(&rc_path, format!("1 ICON \"{}\"\n", ico_escaped))
                .expect("failed to write app.rc");

            embed_resource::compile(&rc_path, embed_resource::NONE)
                .manifest_optional()
                .expect("failed to compile Windows icon resource");
        }
    }
}
