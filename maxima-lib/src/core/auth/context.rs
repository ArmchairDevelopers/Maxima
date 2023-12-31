use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine;
use rand::random;
use ring::hmac::HMAC_SHA256;
use sha2_const::Sha256;

use crate::core::endpoints::API_NUCLEUS_AUTH;

use super::pc_sign::PCSign;

/// Context with utilities for auth flow
pub struct AuthContext<'a> {
    code_verifier: String,
    code_challenge: String,
    pc_sign: PCSign<'a>,
}

impl AuthContext<'_> {
    pub fn new() -> anyhow::Result<Self> {
        let verifier = Self::generate_code_verifier();
        let challenge = Self::generate_challenge(&verifier);
        let signature = PCSign::new()?;
        Ok(Self {
            code_verifier: verifier,
            code_challenge: challenge,
            pc_sign: signature,
        })
    }

    /// Generates 32 byte long buffer used for code_verifier
    fn generate_code_verifier() -> String {
        let rand_bytes: [u8; 32] = random();

        URL_SAFE_NO_PAD.encode(&rand_bytes)
    }

    fn generate_challenge(code_verifier: &String) -> String {
        let hash = Sha256::new().update(code_verifier.as_bytes()).finalize();

        URL_SAFE_NO_PAD.encode(hash)
    }

    pub fn generate_pc_sign(&self) -> String {
        let json_formatted_sign = serde_json::to_string(&self.pc_sign).unwrap();
        let payload = STANDARD_NO_PAD.encode(json_formatted_sign.as_bytes());

        let key = ring::hmac::Key::new(HMAC_SHA256, self.pc_sign.get_sign_key());
        let value = ring::hmac::sign(&key, payload.as_bytes());

        payload.to_string() + "." + STANDARD_NO_PAD.encode(value).as_ref()
    }

    /// Returns String representation of code_verifier
    pub fn get_code_verifier(&self) -> &str {
        self.code_verifier.as_str()
    }

    pub fn get_url(&self) -> String {
        let basic_url = format!("{}?code_challenge_method=S256&client_id=JUNO_PC_CLIENT&response_type=code%20id_token&redirect_uri=qrc:///html/login_successful.html&display=junoClient/login&locale=en_US&sbiod_enabled=true", API_NUCLEUS_AUTH);
        let signature = self.generate_pc_sign();

        let url = reqwest::Url::parse_with_params(
            basic_url.as_str(),
            [
                ("code_challenge", self.code_challenge.as_str()),
                ("pc_sign", signature.as_str()),
                ("nonce", random::<i32>().to_string().as_str()),
            ],
        )
        .expect("Failed to parse the URL");

        url.to_string()
    }
}
