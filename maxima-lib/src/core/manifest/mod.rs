pub mod dip;
pub mod pre_dip;

use dip::DiPManifest;
use pre_dip::PreDiPManifest;
use quick_xml::DeError;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ManifestError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Xml(#[from] DeError),
    #[error(transparent)]
    Native(#[from] crate::util::native::NativeError),
    #[error(transparent)]
    Registry(#[from] crate::util::registry::RegistryError),

    #[error("failed to decode DiPManifest. Weird encoding?")]
    Decode,
    #[error("Unsupported Manifest.\nDiP Attempt: `{dip_attempt:?}`\nPreDiP Attempt: `{pre_dip_attempt:?}`")]
    Unsupported {
        dip_attempt: Box<ManifestError>,
        pre_dip_attempt: Box<ManifestError>,
    },
    #[error("could not find install path for `{0}`")]
    NoInstallPath(String),
}

pub const MANIFEST_RELATIVE_PATH: &str = "__Installer/installerdata.xml";

/// Runs the post-install "touchup" executable through Wine.
///
/// At this point the game files have already been downloaded and written to
/// disk, and the touchup only registers/cleans up the installation. Wine is not
/// guaranteed to work on headless machines (no display server, no Proton/umu
/// runtime), so a failure here must not abort an otherwise finished install or
/// block forever. Otherwise the download appears to hang at ~100%.
#[cfg(unix)]
pub(crate) async fn run_touchup_via_wine(path: PathBuf, args: Vec<PathBuf>) {
    use crate::{
        core::launch::mx_linux_setup,
        unix::wine::{run_wine_command, CommandType},
    };
    use log::warn;
    use std::time::Duration;
    use tokio::time::timeout;

    const TOUCHUP_TIMEOUT: Duration = Duration::from_secs(600);

    if let Err(err) = mx_linux_setup().await {
        warn!("Skipping touchup, could not set up Wine: {err}");
        return;
    }

    match timeout(
        TOUCHUP_TIMEOUT,
        run_wine_command(path, Some(args), None, true, CommandType::Run),
    )
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => warn!("Touchup failed, continuing without it: {err}"),
        Err(_) => warn!(
            "Touchup did not finish within {}s, continuing without it",
            TOUCHUP_TIMEOUT.as_secs()
        ),
    }
}

#[async_trait::async_trait]
pub trait GameManifest: Send + std::fmt::Debug {
    async fn run_touchup(&self, install_path: &PathBuf) -> Result<(), ManifestError>;
    fn execute_path(&self, trial: bool) -> Option<String>;
    fn version(&self) -> Option<String>;
}
#[async_trait::async_trait]
impl GameManifest for DiPManifest {
    async fn run_touchup(&self, install_path: &PathBuf) -> Result<(), ManifestError> {
        self.run_touchup(install_path).await
    }

    fn execute_path(&self, trial: bool) -> Option<String> {
        self.execute_path(trial)
    }

    fn version(&self) -> Option<String> {
        self.version()
    }
}

#[async_trait::async_trait]
impl GameManifest for PreDiPManifest {
    async fn run_touchup(&self, install_path: &PathBuf) -> Result<(), ManifestError> {
        self.run_touchup(install_path).await
    }

    fn execute_path(&self, _: bool) -> Option<String> {
        None // pre-dip games don't have an exe field, most if not all just use info in the offer
    }

    fn version(&self) -> Option<String> {
        self.version()
    }
}

pub async fn read(path: PathBuf) -> Result<Box<dyn GameManifest>, ManifestError> {
    let dip_attempt = DiPManifest::read(&path).await;
    if let Ok(manifest) = dip_attempt {
        return Ok(Box::new(manifest));
    }
    let pre_dip_attempt = PreDiPManifest::read(&path).await;
    if let Ok(manifest) = pre_dip_attempt {
        return Ok(Box::new(manifest));
    }

    Err(ManifestError::Unsupported {
        dip_attempt: dip_attempt.unwrap_err().into(),
        pre_dip_attempt: pre_dip_attempt.unwrap_err().into(),
    })
}
