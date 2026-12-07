pub mod dip;
pub mod pre_dip;

use crate::util::native::platform_path;
use dip::DiPManifest;
use pre_dip::PreDiPManifest;
use quick_xml::DeError;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ManifestError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    ServiceRun(#[from] reqwest::Error),
    #[error(transparent)]
    Xml(#[from] DeError),
    #[error(transparent)]
    Native(#[from] crate::util::native::NativeError),
    #[error(transparent)]
    Registry(#[from] crate::util::registry::RegistryError),

    #[error("failed to decode DiPManifest. Weird encoding?")]
    Decode,
    #[error(
        "Unsupported Manifest.\nDiP Attempt: `{dip_attempt:?}`\nPreDiP Attempt: `{pre_dip_attempt:?}`"
    )]
    Unsupported {
        dip_attempt: Box<ManifestError>,
        pre_dip_attempt: Box<ManifestError>,
    },
    #[error("could not find install path for `{0}`")]
    NoInstallPath(String),
}

pub const MANIFEST_RELATIVE_PATH: &str = "__Installer/installerdata.xml";

pub(super) fn remove_leading_slash(path: &str) -> &str {
    path.strip_prefix('/').unwrap_or(path)
}

pub(super) fn remove_trailing_slash(path: &str) -> &str {
    path.strip_suffix('/').unwrap_or(path)
}

pub(super) fn remove_trailing_backslash(path: &str) -> &str {
    path.strip_suffix('\\').unwrap_or(path)
}

/// https://www.reddit.com/r/rust/comments/11co87m/comment/ja4sy88
fn bytes_to_string(bytes: Vec<u8>) -> Option<String> {
    if let Ok(v) = String::from_utf8(bytes.clone()) {
        return Some(v);
    }

    let u16_bytes: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|a| u16::from_ne_bytes([a[0], a[1]]))
        .collect();

    String::from_utf16(&u16_bytes).ok()
}

pub fn from_bytes<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, ManifestError> {
    let string = bytes_to_string(bytes.to_vec()).ok_or(ManifestError::Decode)?;
    Ok(quick_xml::de::from_str(&string)?)
}

fn split_args(s: &str) -> Result<Vec<String>, ManifestError> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in s.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ' ' if !in_quotes => {
                if !current.is_empty() {
                    args.push(current.clone());
                    current.clear();
                }
            }
            _ => current.push(ch),
        }
    }

    if in_quotes {
        return Err(ManifestError::Decode);
    }

    if !current.is_empty() {
        args.push(current);
    }

    Ok(args)
}

pub async fn load_manifest_from_disk(
    path_to_xml: PathBuf,
) -> Result<Box<dyn GameManifest>, ManifestError> {
    let bytes = tokio::fs::read(&path_to_xml).await?;

    if let Ok(m) = from_bytes::<DiPManifest>(&bytes) {
        return Ok(Box::new(m));
    }

    match from_bytes::<PreDiPManifest>(&bytes) {
        Ok(m) => Ok(Box::new(m)),
        Err(pre_dip_err) => Err(ManifestError::Unsupported {
            dip_attempt: Box::new(ManifestError::Decode),
            pre_dip_attempt: Box::new(pre_dip_err),
        }),
    }
}

#[async_trait::async_trait]
pub trait GameManifest: Send + std::fmt::Debug + Sync {
    fn locale(&self) -> &str;
    fn touchup_path(&self) -> &str;
    fn touchup_parameters(&self) -> &str;

    #[cfg(unix)]
    async fn run_touchup(
        &self,
        install_path: &PathBuf,
        wine_prefix_path: Option<PathBuf>,
    ) -> Result<(), ManifestError> {
        use crate::unix::{
            fs::case_insensitive_path,
            wine::{CommandType, invalidate_mx_wine_registry, run_wine_command},
        };

        let install_path = PathBuf::from(remove_trailing_slash(
            install_path.to_str().ok_or(ManifestError::Decode)?,
        ));
        let args = self.collect_touchup_args(&install_path)?;
        let path = install_path.join(self.touchup_path());
        let path = case_insensitive_path(path).to_string_lossy().to_string();
        run_wine_command(
            path.into(),
            Some(args),
            None,
            true,
            CommandType::Run,
            &wine_prefix_path.unwrap(),
        )
        .await?;
        invalidate_mx_wine_registry().await;
        Ok(())
    }

    #[cfg(windows)]
    async fn run_touchup(
        &self,
        install_path: &PathBuf,
        _wine_prefix_path: Option<PathBuf>,
    ) -> Result<(), ManifestError> {
        use crate::util::native::NativeError;
        use tokio::process::Command;

        let args = self.collect_touchup_args(install_path)?;
        let path = install_path.join(self.touchup_path());
        let status = Command::new(&path).args(&args).spawn()?.wait().await?;

        if !status.success() {
            return Err(ManifestError::Native(NativeError::Command(
                status.code().unwrap_or(0),
            )));
        }

        Ok(())
    }

    fn execute_path(&self, trial: bool) -> Option<String>;
    fn needs_touchup_on_locate(&self) -> bool;
    fn version(&self) -> &str;

    fn collect_touchup_args(&self, install_path: &Path) -> Result<Vec<String>, ManifestError> {
        let install_str = platform_path(
            remove_trailing_backslash(install_path.to_str().ok_or(ManifestError::Decode)?)
                .replace('/', "\\"),
        )
        .to_str()
        .ok_or(ManifestError::Decode)?
        .to_string();

        let expanded = self
            .touchup_parameters()
            .replace("{locale}", self.locale())
            .replace("{installLocation}", &install_str);

        split_args(&expanded)
    }
}

// 2 different thing for windows and unix as only windows needs elevation

#[cfg(windows)]
pub async fn handle_touchup_request(
    install_path: PathBuf,
    _wine_prefix_path: Option<PathBuf>,
    slug: &str,
) -> Result<(), ManifestError> {
    use crate::{
        core::background_service::{BACKGROUND_SERVICE_PORT, ServiceTouchupRequest},
        gameinfo::GameInstallInfo,
    };

    let client = reqwest::Client::new();
    let _ = client
        .post(format!(
            "http://127.0.0.1:{}/touchup",
            BACKGROUND_SERVICE_PORT
        ))
        .json(&ServiceTouchupRequest {
            output_dir: install_path.to_string_lossy().into_owned(),
        })
        .send()
        .await?;
    let game_install_info = GameInstallInfo::new(install_path, None);
    game_install_info.save_to_json(slug);
    Ok(())
}

#[cfg(unix)]
pub async fn handle_touchup_request(
    install_path: PathBuf,
    wine_prefix_path: Option<PathBuf>,
    slug: &str,
) -> Result<(), ManifestError> {
    use crate::gameinfo::GameInstallInfo;

    let manifest = load_manifest_from_disk(install_path.join(MANIFEST_RELATIVE_PATH))
        .await
        .unwrap();
    let result = manifest
        .run_touchup(&install_path, wine_prefix_path.clone())
        .await;
    if std::env::var("MAXIMA_FORCE_INSTALL").is_err() {
        // Added for GardenGate Author
        result?;
    }
    let game_install_info = GameInstallInfo::new(install_path, wine_prefix_path);
    game_install_info.save_to_json(slug);
    Ok(())
}
