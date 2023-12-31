use std::{fs, sync::Arc};

use anyhow::Result;
use derive_getters::Getters;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::{util::native::maxima_dir, core::Maxima};

const FILE: &str = "auth.toml";

#[derive(Default, Serialize, Deserialize)]
pub struct StoredAuth {
    access_token: String,
    refresh_token: String,
    expiry_time: u32,
    user_id: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct AuthStorage {
    access_token: String,
    refresh_token: String,
    expiry_time: u32,
}

impl AuthStorage {
    pub fn load() -> Result<AuthStorage> {
        let file = maxima_dir()?.join(FILE);
        if !file.exists() {
            return Ok(Self::default());
        }
    
        let data = fs::read_to_string(file)?;
        Ok(toml::from_str(&data)?)
    }

    pub fn save(&self) -> Result<()> {
        let file = maxima_dir()?.join(FILE);
        fs::write(file, toml::to_string(&self)?)?;
        Ok(())
    }

    pub fn validate() {

    }
}
