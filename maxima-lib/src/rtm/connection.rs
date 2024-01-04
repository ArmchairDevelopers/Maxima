use std::{sync::Arc, time::Duration};

use anyhow::Result;
use futures::{stream::SplitSink, SinkExt, StreamExt};
use prost::{
    bytes::{Buf, BufMut, Bytes, BytesMut},
    Message,
};
use reqwest::Url;
use tokio::{net::TcpStream, sync::Mutex};
use tokio_tungstenite::{connect_async, tungstenite, MaybeTlsStream, WebSocketStream};

use super::proto::{
    communication_v1::Body, BasicPresenceType, Communication, CommunicationV1, LoginRequestV3,
    PlatformV1, Player, PresenceSubscribeV1, PresenceUpdateV1, UserType, RichPresenceV1, RichPresenceType, HeartbeatV1, SessionCleanupV1,
};

macro_rules! make_rtm_body {
    ($body_name:ident, $comm_name:ident, $comm_initializer:tt) => {
        Body::$body_name($comm_name $comm_initializer)
    };
}

pub struct RealTimeMessagingConnection {
    writer: SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, tungstenite::Message>,
}

pub type LockedRealTimeMessagingConnection = Arc<Mutex<RealTimeMessagingConnection>>;

impl RealTimeMessagingConnection {
    pub async fn new() -> Result<LockedRealTimeMessagingConnection> {
        let url = Url::parse("wss://rtm.tnt-ea.com:8095/websocket").unwrap();

        let (ws_stream, _) = connect_async(url).await?;
        let (writer, read) = ws_stream.split();

        let locked = Arc::new(Mutex::new(Self { writer }));

        let locked_copy = locked.clone();
        tokio::task::spawn(async move {
            read.for_each(|rx| async {
                let msg = rx.unwrap();
                let data = msg.into_data();

                let mut bytes = Bytes::from(data);
                let size = bytes.get_i32();

                let data_backup = bytes.clone();

                log::info!("Got message {}/{}", bytes.len(), size);
                let communication = Communication::decode(bytes).unwrap();
                log::info!("Message: {:?}", communication);

                let body = communication.v1.unwrap().body;
                if body.is_none() {
                    std::fs::write("rtm_data", data_backup).unwrap();
                    log::warn!("Null RTM response, write the data to rtm_data!");
                    return;
                }

                match body.unwrap() {
                    Body::Success(success) => {
                        match success.body.unwrap() {
                            crate::rtm::proto::success_v1::Body::LoginV3Response(_) => {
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

                                // We have to expire our old sessions or else they'll "log out" after we log in and we'll be offline to everyone
                                // Wtf?
                                locked_copy
                                    .lock()
                                    .await
                                    .session_cleanup("origin:1011285312028:-840290673")
                                    .await
                                    .unwrap();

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
        });

        let locked_copy2 = locked.clone();
        tokio::task::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;

                locked_copy2
                    .lock()
                    .await
                    .heartbeat()
                    .await
                    .unwrap();
            }
        });

        Ok(locked)
    }

    pub async fn send_request(&mut self, request: Body) -> Result<()> {
        let communication = Communication {
            v1: Some(CommunicationV1 {
                request_id: "test-request-1".to_owned(),
                body: Some(request),
            }),
        };

        let mut buf = BytesMut::new();
        buf.put_i32(communication.encoded_len() as i32);

        communication.encode(&mut buf).unwrap();
        self.writer
            .send(tungstenite::Message::Binary(buf.to_vec()))
            .await?;

        Ok(())
    }

    pub async fn login_request(&mut self) -> Result<()> {
        self.send_request(make_rtm_body!(LoginRequestV3, LoginRequestV3, {
            token: "".to_owned(),
            reconnect: false,
            heartbeat: false,
            user_type: UserType::Nucleus as i32,
            product_id: "origin".to_owned(),
            platform: PlatformV1::Web as i32,
            client_version: "{\"clientType\":\"ClientWeb\",\"version\":\"juno-spa-0.0.1-77658-m284b31458-mxa\",\"integrations\":\"LoginV3\"}".to_owned(),
            //session_key: Some("origin:1011285312028:-1089447619".to_owned()),
            session_key: None,
            //force_disconnect_session_key: Some("origin:1011285312028:1350763344".to_owned()),
            force_disconnect_session_key: None,
        })).await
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
        self.send_request(make_rtm_body!(Heartbeat, HeartbeatV1, {})).await
    }

    pub async fn session_cleanup(&mut self, session_key: &str) -> Result<()> {
        self.send_request(make_rtm_body!(SessionCleanupV1, SessionCleanupV1, {
            session_key: session_key.to_owned()
        })).await
    }
}
