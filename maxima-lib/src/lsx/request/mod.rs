pub mod account;
pub mod auth;
pub mod challenge;
pub mod config;
pub mod core;
pub mod game;
pub mod igo;
pub mod license;
pub mod offer;
pub mod profile;
pub mod progressive_install;
pub mod voip;

use crate::core::auth::storage::{AuthError, TokenError};
use crate::core::ecommerce::ECommerceError;
use crate::core::service_layer::ServiceLayerError;
use crate::core::CacheRetrievalError;
use crate::ooa::LicenseError;
use crate::util::native::NativeError;
use std::convert::Infallible;
use std::num::ParseIntError;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum LSXRequestError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    ServiceLayer(#[from] ServiceLayerError),
    #[error(transparent)]
    Native(#[from] NativeError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    ParseInt(#[from] ParseIntError),
    #[error(transparent)]
    Cache(#[from] CacheRetrievalError),
    #[error(transparent)]
    AuthToken(#[from] TokenError),
    #[error(transparent)]
    License(#[from] LicenseError),
    #[error(transparent)]
    Infallible(#[from] Infallible),
    #[error(transparent)]
    ECommerce(#[from] ECommerceError),

    #[error("invalid challenge response")]
    InvalidChallengeResponse,
    #[error("unknown LSX encryption version")]
    UnknownEncryption,
    #[error("failed to retrieve Denuvo token")]
    Denuvo,
}
