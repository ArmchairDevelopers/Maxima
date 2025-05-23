use anyhow::{bail, Result};
use base64::{engine::general_purpose, Engine};
use lazy_static::lazy_static;
use log::debug;
use regex::Regex;
use serde::Serialize;

use crate::{
    unix::wine::{run_wine_command, CommandType},
    util::native::{module_path, NativeError},
};

lazy_static! {
    static ref PID_PATTERN: Regex = Regex::new(r"wine-helper: PID (.*)").unwrap();
}

#[derive(Default, Serialize)]
pub struct WineGetPidArgs {
    pub launch_id: String,
    pub name: String,
}

#[derive(Default, Serialize)]
pub struct WineInjectArgs {
    pub pid: u32,
    pub path: String,
}

pub async fn wine_get_pid(launch_id: &str, name: &str) -> Result<u32, NativeError> {
    debug!("Searching for wine PID for {}", name);

    let launch_args = WineGetPidArgs {
        launch_id: launch_id.to_owned(),
        name: name.to_owned(),
    };

    let b64 = general_purpose::STANDARD.encode(serde_json::to_string(&launch_args)?);
    let output = run_wine_command(
        module_path()?
            .parent()
            .ok_or(NativeError::MissingParent)?
            .join("wine-helper.exe")
            .to_str()
            .ok_or(NativeError::Stringify)?,
        Some(vec!["get_pid", b64.as_str()]),
        None,
        true,
        CommandType::RunInPrefix,
    )
    .await?;

    if output.contains("Failed to find PID") {
        return Err(NativeError::Pid);
    }

    let pid = PID_PATTERN.captures(&output);
    if pid.is_none() {
        return Err(NativeError::PidPattern);
    }

    let pid = pid.unwrap().get(1).unwrap().as_str();
    Ok(pid.parse()?)
}

pub async fn request_library_injection(pid: u32, path: &str) -> Result<(), NativeError> {
    debug!("Injecting {}", path);

    let launch_args = WineInjectArgs {
        pid,
        path: path.to_owned(),
    };

    let b64 = general_purpose::STANDARD.encode(serde_json::to_string(&launch_args)?);
    run_wine_command(
        module_path()?
            .parent()
            .ok_or(NativeError::MissingParent)?
            .join("wine-helper.exe")
            .to_str()
            .ok_or(NativeError::Stringify)?,
        Some(vec!["inject", b64.as_str()]),
        None,
        false,
        CommandType::RunInPrefix,
    )
    .await?;

    Ok(())
}
