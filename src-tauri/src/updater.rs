use crate::{
    error::{AppError, Result},
    net,
    queue::Queue,
};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::{watch, Mutex};
use url::Url;

const RELEASES: &str = "https://github.com/raphaelmounirpro-creator/Audio-Forge/releases";
const GITHUB: &[&str] = &[
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];
const MAX_MANIFEST: usize = 32 * 1024;
const MAX_INSTALLER: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct UpdateInstallation(Mutex<()>);

fn invalid_update() -> AppError {
    AppError::new(
        "APP_UPDATE_INVALID",
        "Les informations de mise à jour sont invalides.",
    )
}

fn validate_asset(version: &str, url: &Url, hash: &str) -> Result<()> {
    if version.split('.').count() != 3
        || !version.split('.').all(|part| part.parse::<u64>().is_ok())
        || url.as_str()
            != format!("{RELEASES}/download/v{version}/AudioForge_{version}_x64-setup.exe")
        || hash.len() != 64
        || !hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(invalid_update());
    }
    Ok(())
}

fn expected_hash(update: &Update) -> Result<&str> {
    let hash = update.raw_json["sha256"]
        .as_str()
        .ok_or_else(invalid_update)?;
    validate_asset(&update.version, &update.download_url, hash)?;
    Ok(hash)
}

async fn find_update(app: &tauri::AppHandle) -> Result<Option<Update>> {
    let url = Url::parse(&format!("{RELEASES}/latest/download/latest.json"))
        .map_err(AppError::internal)?;
    let (_sender, mut cancel) = watch::channel(false);
    let manifest = net::run(
        &mut cancel,
        Duration::from_secs(12),
        move |client| {
            let response = client.request(&url, "GET", GITHUB, "Accept: application/json\r\n")?;
            match response.status {
                404 => Ok(None),
                200 => Ok(Some(serde_json::from_slice(&response.body(MAX_MANIFEST)?)?)),
                _ => Err(net::network(
                    "GitHub ne peut pas fournir les mises à jour pour le moment.",
                )),
            }
        },
        |_| {},
    )
    .await
    .map_err(|_| {
        net::network("Vérification indisponible. Réessayez lorsque GitHub est accessible.")
    })?;
    let Some(manifest) = manifest else {
        return Ok(None);
    };
    let update = app
        .updater()
        .and_then(|updater| updater.restore_update(manifest))
        .map_err(|_| invalid_update())?;
    if let Some(update) = &update {
        expected_hash(update)?;
    }
    Ok(update)
}

#[tauri::command]
pub(crate) async fn check_app_update(app: tauri::AppHandle) -> Result<Option<String>> {
    Ok(find_update(&app).await?.map(|update| update.version))
}

#[tauri::command]
pub(crate) async fn install_app_update(
    app: tauri::AppHandle,
    queue: tauri::State<'_, Arc<Queue>>,
    installation: tauri::State<'_, UpdateInstallation>,
    version: String,
) -> Result<()> {
    let _guard = installation
        .0
        .try_lock()
        .map_err(|_| AppError::new("APP_UPDATE_BUSY", "Une mise à jour est déjà en cours."))?;
    queue.when_idle(|| Ok(()))?;
    let update = find_update(&app)
        .await?
        .filter(|update| update.version == version)
        .ok_or_else(|| {
            AppError::new(
                "APP_UPDATE_CHANGED",
                "La version a changé. Vérifiez à nouveau les mises à jour.",
            )
        })?;
    let hash = expected_hash(&update)?;
    let url = update.download_url.clone();
    let (_sender, mut cancel) = watch::channel(false);
    let bytes = net::run(
        &mut cancel,
        Duration::from_secs(120),
        move |client| client.read(&url, GITHUB, "application/octet-stream", MAX_INSTALLER),
        |_| {},
    )
    .await?;
    if format!("{:x}", Sha256::digest(&bytes)) != hash {
        return Err(AppError::new(
            "APP_UPDATE_HASH",
            "L’empreinte de l’installateur est incorrecte.",
        ));
    }
    queue.when_idle(|| {
        // Tauri checks the bundled public key and signed version before executing NSIS.
        update.install(bytes).map_err(|_| {
            AppError::new(
                "APP_UPDATE_INSTALL",
                "La mise à jour n’a pas pu être vérifiée ou installée.",
            )
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_exact_github_asset_and_hash() {
        let url = Url::parse(&format!(
            "{RELEASES}/download/v0.1.2/AudioForge_0.1.2_x64-setup.exe"
        ))
        .unwrap();
        let hash = "ab".repeat(32);
        assert!(validate_asset("0.1.2", &url, &hash).is_ok());
        assert!(validate_asset("0.1.3", &url, &hash).is_err());
        assert!(validate_asset("0.1.2", &url, "SHA256").is_err());
        let mut other = url;
        other.set_host(Some("example.org")).unwrap();
        assert!(validate_asset("0.1.2", &other, &hash).is_err());
    }
}
