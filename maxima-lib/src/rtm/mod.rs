use anyhow::Result;

use self::connection::{RealTimeMessagingConnection, LockedRealTimeMessagingConnection};

pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/eadp.rtm.rs"));
}

pub mod connection;

pub struct RealTimeMessagingClient {
    connection: Option<LockedRealTimeMessagingConnection>,
}

impl RealTimeMessagingClient {
    pub fn new() -> Self {
        Self { connection: None }
    }

    pub async fn connect(&mut self) -> Result<()> {
        self.connection = Some(RealTimeMessagingConnection::new().await?);
        Ok(())
    }

    pub async fn login(&mut self) -> Result<()> {
        self.connection.as_mut().unwrap().lock().await.login_request().await
    }
}
