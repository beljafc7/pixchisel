//! Build a static GitHub Releases manifest from final, signed update packages.
//! Verify each package with the same public key and plugin as the installed app.
use serde_json::{json, Value};
use std::{env, error::Error, fs, path::PathBuf};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::UpdaterExt;

fn verifier() -> Result<tauri::App<tauri::test::MockRuntime>, Box<dyn Error>> {
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json"))?;
    let mut context = mock_context(noop_assets());
    context
        .config_mut()
        .plugins
        .0
        .insert("updater".into(), config["plugins"]["updater"].clone());
    context.package_info_mut().version = "0.0.0".parse()?;
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)?;
    Ok(app)
}

fn main() -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(env::args_os().nth(1).ok_or("Pass the release directory")?);
    let version = env!("CARGO_PKG_VERSION");
    let app = verifier()?;
    let mut manifest = json!({ "version": version, "platforms": {} });
    for (target, suffix) in [
        ("darwin-x86_64", "x64.app.tar.gz"),
        ("darwin-aarch64", "aarch64.app.tar.gz"),
        ("windows-x86_64", "x64-setup.exe"),
    ] {
        let name = format!("PixChisel_{version}_{suffix}");
        let path = directory.join(&name);
        let signature = directory.join(format!("{name}.sig"));
        if !path.try_exists()? && !signature.try_exists()? {
            continue;
        }
        let signature = fs::read_to_string(signature)?;
        manifest["platforms"][target] = json!({
            "url": format!("https://github.com/beljafc7/pixchisel/releases/download/v{version}/{name}"),
            "signature": signature.trim(),
        });
        let update = app
            .updater_builder()
            .target(target)
            .build()?
            .restore_update(manifest.clone())?
            .ok_or("Invalid release version")?;
        update.verify(&fs::read(path)?)?;
        println!("Verified {target} {version}");
    }
    if manifest["platforms"] == json!({}) {
        return Err("No signed packages found for this version".into());
    }
    fs::write(
        directory.join("latest.json"),
        serde_json::to_string_pretty(&manifest)? + "\n",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_malformed_signatures_cannot_approve_packages() {
        let app = verifier().unwrap();
        let updater = app
            .updater_builder()
            .target("darwin-x86_64")
            .build()
            .unwrap();
        let mut manifest = json!({
            "version": "1.0.0",
            "platforms": { "darwin-x86_64": { "url": "https://example.org/app.tar.gz" } }
        });
        assert!(updater.restore_update(manifest.clone()).is_err());
        manifest["platforms"]["darwin-x86_64"]["signature"] = json!("invalid");
        let update = updater.restore_update(manifest).unwrap().unwrap();
        assert!(update.verify(b"invalid").is_err());
    }

    // Release QA only. Exercise the real plugin against a new disposable app,
    // never the running application or an installed copy.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires PIXCHISEL_UPDATE_DIR containing signed macOS release files"]
    fn signed_mac_package_installs_into_a_temporary_bundle() -> Result<(), Box<dyn Error>> {
        let assets = PathBuf::from(env::var("PIXCHISEL_UPDATE_DIR")?);
        let mut manifest: Value = serde_json::from_slice(&fs::read(assets.join("latest.json"))?)?;
        let app = verifier()?;
        let root =
            env::temp_dir().join(format!("pixchisel-update-test-{}.app", std::process::id()));
        fs::create_dir(&root)?;
        let exe = root.join("Contents/MacOS/pixchisel");
        fs::create_dir_all(exe.parent().unwrap())?;
        fs::write(&exe, b"previous version")?;
        let updater = app.updater_builder().executable_path(&exe).build()?;
        let update = updater.restore_update(manifest.clone())?.unwrap();
        let name = update
            .download_url
            .path_segments()
            .unwrap()
            .next_back()
            .unwrap();
        let mut bytes = fs::read(assets.join(name))?;
        manifest["version"] = json!("100.0.0");
        assert!(updater
            .restore_update(manifest)?
            .unwrap()
            .verify(&bytes)
            .is_err());
        bytes[0] ^= 1;
        assert!(update.install(&bytes).is_err());
        assert_eq!(fs::read(&exe)?, b"previous version");
        bytes[0] ^= 1;
        update.install(bytes)?;
        assert!(exe.metadata()?.len() > 1024);
        assert!(root.join("Contents/Info.plist").is_file());
        fs::remove_dir_all(&root)?;
        Ok(())
    }
}
