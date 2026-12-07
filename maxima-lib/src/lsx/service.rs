use log::{info, warn};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::mpsc::Receiver;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::lsx::connection::LSXConnectionError;
use crate::{core::LockedMaxima, lsx::connection::Connection};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum LSXServerError {
    #[error(transparent)]
    Conn(#[from] LSXConnectionError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub async fn start_server(port: u16, maxima: LockedMaxima) -> Result<(), LSXServerError> {
    let addr = format!("127.0.0.1:{}", port);

    let listener = TcpListener::bind(&addr).await?;
    info!("Listening on: {}", addr);

    loop {
        let (socket, addr) = match listener.accept().await {
            Ok(s) => s,
            Err(err) => return Err(LSXServerError::Io(err)),
        };

        socket.set_nodelay(true)?;
        let (tx, rx) = tokio::sync::mpsc::channel(100);
        let (socket_read, socket_write) = socket.into_split();
        let maxima = maxima.clone();
        info!("New LSX connection: {:?}", addr);

        let mut conn = match Connection::new(maxima.clone(), socket_read, tx).await {
            Ok(c) => c,
            Err(err) => {
                warn!("Failed to establish LSX connection: {}", err);
                continue;
            }
        };

        conn.queue_challenge().await?;
        let mut maxima_locked = maxima.lock().await;
        maxima_locked.inc_connected_lsx();
        maxima_locked.set_player_started();
        drop(maxima_locked);

        tokio::spawn(async move {
            if let Err(err) = handle_client(conn, rx, socket_write, maxima.clone()).await {
                warn!("LSX connection error: {}", err);
            }
        });
    }
}

pub async fn handle_client(
    mut conn: Connection,
    mut rx: Receiver<String>,
    mut socket_write: OwnedWriteHalf,
    maxima: LockedMaxima,
) -> Result<(), LSXServerError> {
    let cancel_token = CancellationToken::new();

    let read_cancel_token = cancel_token.clone();
    let read_task: JoinHandle<Result<(), LSXServerError>> = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = read_cancel_token.cancelled() => return Ok(()),
                result = conn.read_incoming_messages() => {
                    if let Err(err) = result {
                        read_cancel_token.cancel();
                        return Err(LSXServerError::Conn(err));
                    }
                }
            }
        }
    });

    let write_task: JoinHandle<Result<(), LSXServerError>> = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel_token.cancelled() => return Ok(()),
                msg = rx.recv() => match msg {
                    Some(msg) => {
                        if let Err(err) = socket_write.write_all(msg.as_bytes()).await {
                            cancel_token.cancel();
                            return Err(LSXServerError::Io(err));
                        }
                    }
                    None => return Ok(()),
                }
            }
        }
    });

    let _ = tokio::join!(read_task, write_task);
    maxima.lock().await.dec_connected_lsx();
    Ok(())
}
