pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/eadp.rtm.rs"));
}

pub mod client;
pub mod connection;

#[derive(thiserror::Error, Debug)]
pub enum RtmError {
    #[error(transparent)]
    Auth(#[from] crate::core::auth::storage::AuthError),
    #[error(transparent)]
    Decode(#[from] prost::DecodeError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Send(#[from] tokio::sync::mpsc::error::SendError<connection::RtmRequest>),
    #[error(transparent)]
    Token(#[from] crate::core::auth::storage::TokenError),

    #[error("login failed")]
    Login,
    #[error("response had no body")]
    NoBody,
    #[error("invalid or missing client version")]
    InvalidClientVersion,
    #[error("got unhandled RPC update {0:?}")]
    UnhandledUpdate(proto::communication_v1::Body),
}
