use anyhow::Result;

use crate::core::auth::storage::LockedAuthStorage;

use self::connection::{LockedRealTimeMessagingConnection, RealTimeMessagingConnection};

pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/eadp.rtm.rs"));
}

pub mod connection;

pub struct RealTimeMessagingClient {
    auth: LockedAuthStorage,
    connection: Option<LockedRealTimeMessagingConnection>,
}

impl RealTimeMessagingClient {
    pub fn new(auth: LockedAuthStorage) -> Self {
        Self {
            auth,
            connection: None,
        }
    }

    pub async fn connect(&mut self) -> Result<()> {
        self.connection = Some(RealTimeMessagingConnection::new(self.auth.clone()).await?);
        Ok(())
    }

    pub async fn login(&mut self) -> Result<()> {
        self.connection
            .as_mut()
            .unwrap()
            .lock()
            .await
            .login_request()
            .await
    }
}
