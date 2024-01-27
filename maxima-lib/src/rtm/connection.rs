use core::slice::SlicePattern;
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use derive_getters::Getters;
use futures::{stream::SplitSink, SinkExt, StreamExt};
use log::{debug, info, warn};
use prost::{
    bytes::{Buf, BufMut, Bytes, BytesMut},
    Message,
};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use tokio::{
    io::AsyncWriteExt,
    net::{tcp::OwnedWriteHalf, TcpStream},
    sync::Mutex,
};
use tokio_tungstenite::{connect_async, tungstenite, MaybeTlsStream, WebSocketStream};

use crate::core::auth::storage::LockedAuthStorage;

use super::proto::{
    communication_v1::Body, BasicPresenceType, Communication, CommunicationV1, HeartbeatV1,
    LoginRequestV3, LoginV3Response, PlatformV1, Player, PresenceSubscribeV1, PresenceUpdateV1,
    PresenceV1, RichPresenceType, RichPresenceV1, SessionCleanupV1, UserType,
};

macro_rules! make_rtm_body {
    ($body_name:ident, $comm_name:ident, $comm_initializer:tt) => {
        Body::$body_name($comm_name $comm_initializer)
    };
}

// For a websocket instead: wss://rtm.tnt-ea.com:8095/websocket
pub const RTM_HOST: &str = "rtm.tnt-ea.com:9000";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientVersion {
    client_type: String,
    version: String,
    integrations: String,
}

struct RtmRequest {
    pub id: String,
}

#[derive(Getters)]
struct RtmResponse<T> {
    id: String,
    response: T,
}

#[async_trait::async_trait]
pub trait RtmEventHandler {
    async fn handle_login_response(&mut self, response: RtmResponse<LoginV3Response>) {}
    async fn handle_presence_update(&mut self, presence: PresenceV1) {}
}

pub struct RealTimeMessagingConnection {
    auth: LockedAuthStorage,
    //writer: SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, tungstenite::Message>,
    stream: OwnedWriteHalf,
    event_handlers: Vec<Box<dyn RtmEventHandler>>,
    request_index: u32,
}

pub type LockedRealTimeMessagingConnection = Arc<Mutex<RealTimeMessagingConnection>>;

impl RealTimeMessagingConnection {
    pub async fn new(auth: LockedAuthStorage) -> Result<LockedRealTimeMessagingConnection> {
        let stream = TcpStream::connect(RTM_HOST).await?;
        let (read, write) = stream.into_split();

        let locked = Arc::new(Mutex::new(Self {
            auth,
            stream: write,
            event_handlers: Vec::new(),
            request_index: 0,
        }));

        let locked_copy = locked.clone();
        tokio::task::spawn(async move {
            loop {
                // Wait for the socket to be readable
                stream.readable().await?;

                read.try_read(buf)
                    .for_each(|rx| async {
                        let msg = rx.unwrap();
                        let data = msg.into_data();

                        let mut bytes = Bytes::from(data);
                        let size = bytes.get_i32();

                        let data_backup = bytes.clone();

                        debug!("Got RTM message {}/{}", bytes.len(), size);
                        let communication = Communication::decode(bytes).unwrap();
                        info!("Message: {:?}", communication);

                        let body = communication.v1.unwrap().body;
                        if body.is_none() {
                            std::fs::write("rtm_data", data_backup).unwrap();
                            warn!("Null RTM response, write the data to rtm_data!");
                            return;
                        }

                        match body.unwrap() {
                            Body::Success(success) => {
                                if success.body.is_none() {
                                    return;
                                }

                                match success.body.unwrap() {
                                    crate::rtm::proto::success_v1::Body::LoginV3Response(
                                        response,
                                    ) => {
                                        for ele in response.connected_sessions {
                                            let platform =
                                                PlatformV1::try_from(ele.platform).unwrap();
                                            if platform != PlatformV1::Pc {
                                                continue;
                                            }

                                            locked_copy
                                                .lock()
                                                .await
                                                .session_cleanup(&ele.session_key)
                                                .await
                                                .unwrap();
                                        }

                                        locked_copy
                                            .lock()
                                            .await
                                            .presence_subscribe(vec![Player {
                                                player_id: "1011285312028".to_owned(),
                                                product_id: "origin".to_owned(),
                                            }])
                                            .await
                                            .unwrap();
                                        log::info!("Sent subscribe");

                                        locked_copy
                                            .lock()
                                            .await
                                            .presence_update(include_str!("test.json"))
                                            .await
                                            .unwrap();
                                        log::info!("Sent update");
                                    }
                                };
                            }
                            _ => {}
                        };
                    })
                    .await;
            }
        });

        let locked_copy2 = locked.clone();
        tokio::task::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;

                locked_copy2.lock().await.heartbeat().await.unwrap();
            }
        });

        Ok(locked)
    }

    pub async fn send_request(&mut self, request: Body) -> Result<()> {
        let secs_since_epoch = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();

        let communication = Communication {
            v1: Some(CommunicationV1 {
                request_id: format!(
                    "c-{}-{}-{}",
                    self.request_index, secs_since_epoch, secs_since_epoch
                ),
                body: Some(request),
            }),
        };

        self.request_index += 1;

        let mut buf = BytesMut::new();
        buf.put_i32(communication.encoded_len() as i32);

        communication.encode(&mut buf).unwrap();
        self.stream.write_all(&buf.as_slice()).await?;

        Ok(())
    }

    pub async fn login_request(&mut self) -> Result<()> {
        let token = self
            .auth
            .lock()
            .await
            .access_token()
            .await
            .unwrap()
            .unwrap()
            .to_owned();

        let version = format!(
            "{}-{}-mxa",
            env!("CARGO_CRATE_NAME"),
            env!("CARGO_PKG_VERSION")
        );
        info!("Connecting to RTM with version {}", version);

        let client_version = ClientVersion {
            client_type: "Client".to_owned(),
            version,
            integrations: "".to_owned(),
        };

        self.send_request(make_rtm_body!(LoginRequestV3, LoginRequestV3, {
            token,
            reconnect: false,
            heartbeat: true,
            user_type: UserType::Nucleus as i32,
            product_id: "origin".to_owned(),
            platform: PlatformV1::Pc as i32,
            client_version: serde_json::to_string(&client_version)?,
            //session_key: Some("origin:1011285312028:-1089447619".to_owned()),
            session_key: None,
            //force_disconnect_session_key: Some("origin:1011285312028:1350763344".to_owned()),
            force_disconnect_session_key: None,
        }))
        .await
    }

    pub async fn presence_update(&mut self, status: &str) -> Result<()> {
        self.send_request(make_rtm_body!(PresenceUpdate, PresenceUpdateV1, {
            status: "".to_owned(),
            basic_presence_type: BasicPresenceType::Online as i32,
            user_defined_presence: "".to_owned(),
            rich_presence: Some(RichPresenceV1 {
                game: "Test".to_owned(),
                platform: PlatformV1::Pc as i32,
                game_mode_type: "".to_owned(),
                game_mode: "".to_owned(),
                game_session_data: "".to_owned(),
                rich_presence_type: RichPresenceType::UnknownRichPresence as i32,
                start_timestamp: "".to_owned(),
                end_timestamp: "".to_owned(),
                custom_rich_presence_data: "{\n\"gameProductId\":\"Origin.OFR.50.0002148\",\n\"version\":1\n}".to_owned()
            })
        }))
        .await
    }

    pub async fn presence_subscribe(&mut self, players: Vec<Player>) -> Result<()> {
        self.send_request(make_rtm_body!(PresenceSubscribe, PresenceSubscribeV1, {
            players
        }))
        .await
    }

    pub async fn heartbeat(&mut self) -> Result<()> {
        self.send_request(make_rtm_body!(Heartbeat, HeartbeatV1, {}))
            .await
    }

    pub async fn session_cleanup(&mut self, session_key: &str) -> Result<()> {
        self.send_request(make_rtm_body!(SessionCleanupV1, SessionCleanupV1, {
            session_key: session_key.to_owned()
        }))
        .await
    }
}
