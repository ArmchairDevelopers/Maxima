use std::{
    io,
    path::Path,
    pin::Pin,
    task::{self, Poll},
};

use anyhow::{Result, bail};
use async_compression::tokio::write::DeflateDecoder;
use bytes::Bytes;
use futures::{Stream, StreamExt, TryStreamExt};
use log::{debug, error};
use reqwest::{Client, StatusCode};
use rustls::compress;
use strum_macros::Display;
use tokio::{
    fs::{OpenOptions, create_dir_all},
    io::{AsyncSeekExt, AsyncWrite, AsyncWriteExt, BufReader},
};
use tokio_util::compat::FuturesAsyncReadCompatExt;

use crate::content::{manager::ProgressCallback, zip::CompressionType};

use super::zip::{ZipFile, ZipFileEntry};

const MAX_RETRIES: u32 = 3;

pub struct ZipDownloader {
    url: String,
    client: Client,
    manifest: ZipFile,
}

impl ZipDownloader {
    pub async fn new(url: &str) -> Result<Self> {
        let manifest = ZipFile::fetch(url).await?;
        Ok(Self {
            url: url.to_owned(),
            client: Client::builder().build()?,
            manifest,
        })
    }

    pub fn manifest(&self) -> &ZipFile {
        &self.manifest
    }

    pub async fn download_single_file(
        &self,
        entry: &ZipFileEntry,
        output_dir: &Path,
        progress_callback: ProgressCallback,
    ) -> Result<u64> {
        let file_path = output_dir.join(entry.name());

        if let Some(parent) = file_path.parent().filter(|p| !p.exists()) {
            debug!("Creating {}", parent.display());
            create_dir_all(parent).await?;
        }

        let name = entry.name().replace('\\', "/");
        let file_path = output_dir.join(&name);

        if name.ends_with('/') {
            if !file_path.exists() {
                create_dir_all(&file_path).await?;
            }
            return Ok(0);
        }

        if *entry.uncompressed_size() == 0 {
            debug!("{} is empty", entry.name());
            progress_callback(*entry.compressed_size() as usize);
            return Ok(*entry.compressed_size() as u64); // At worst, no op. At best bug prevention
        }

        if file_path.exists()
            && *entry.uncompressed_size() as u64 == tokio::fs::metadata(&file_path).await?.len()
            && crc32fast::hash(&tokio::fs::read(&file_path).await?) == *entry.crc32()
        {
            progress_callback(*entry.compressed_size() as usize);
            return Ok(*entry.compressed_size() as u64);
        }

        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .open(&file_path)
            .await?;

        let compressed_offset = match entry.compression_type() {
            CompressionType::None => {
                file.seek(io::SeekFrom::End(0)).await?;
                tokio::fs::metadata(&file_path).await?.len()
            }
            CompressionType::Deflate => 0,
        };

        let writer = tokio::io::BufWriter::new(file);
        let mut writer: Box<dyn AsyncWrite + Unpin + Send> = match entry.compression_type() {
            CompressionType::None => Box::new(writer),
            CompressionType::Deflate => {
                let decoder = DeflateDecoder::new(writer);
                Box::new(decoder)
            }
        };

        progress_callback(compressed_offset as usize);
        let offset = entry.data_offset();
        let start_offset = offset + compressed_offset as i64; // Add compressed offset, not decompressed
        let end_offset = offset + entry.compressed_size() - 1;

        debug!(
            "Requesting range: {}-{} (entry compressed size: {})",
            start_offset,
            end_offset,
            entry.compressed_size()
        );

        if start_offset > end_offset {
            bail!(
                "Invalid range calculation: start {} > end {}",
                start_offset,
                end_offset
            );
        }

        let range = format!("bytes={}-{}", start_offset, end_offset);
        debug!("Type: {:?} | range: {}", entry.compression_type(), range);

        let mut attempt = 0;
        let data = loop {
            attempt += 1;
            match self
                .client
                .get(&self.url)
                .header("range", range.clone())
                .send()
                .await
            {
                Ok(res) => {
                    // A resuming request that gets 200 instead of 206 would
                    // replay the whole stream and corrupt the output.
                    if compressed_offset > 0 && res.status() != StatusCode::PARTIAL_CONTENT {
                        bail!("server ignored Range request (status {})", res.status());
                    }
                    if !res.status().is_success() {
                        bail!("download failed with status {}", res.status());
                    }
                    break res;
                }
                Err(err) if attempt < MAX_RETRIES => {
                    error!(
                        "Failed to download ({}) attempt {attempt}: {err}",
                        file_path.display()
                    );
                    tokio::time::sleep(std::time::Duration::from_secs(1 << attempt)).await;
                }
                Err(err) => return Err(err.into()),
            }
        };

        let stream = ByteCountingStream::new(data.bytes_stream(), progress_callback);
        let mut stream_reader = BufReader::new(stream.into_async_read().compat());

        tokio::io::copy(&mut stream_reader, &mut writer).await?;
        writer.shutdown().await?; // flush decoder + BufWriter to disk
        Ok(compressed_offset)
    }
}

struct ByteCountingStream<S> {
    inner: S,
    byte_count: usize,
    progress_callback: ProgressCallback,
}

impl<S> ByteCountingStream<S>
where
    S: Stream<Item = Result<Bytes, reqwest::Error>>,
{
    fn new(inner: S, progress_callback: ProgressCallback) -> Self {
        Self {
            inner,
            byte_count: 0,
            progress_callback,
        }
    }
}

#[derive(Debug, Display)]
pub enum DownloadError {
    DownloadFailed(usize),
}

impl std::error::Error for DownloadError {}

impl<S> Stream for ByteCountingStream<S>
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Unpin,
{
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<Option<Self::Item>> {
        match self.inner.poll_next_unpin(cx) {
            Poll::Ready(Some(Ok(chunk))) => {
                (self.progress_callback)(chunk.len());
                self.byte_count += chunk.len();
                Poll::Ready(Some(Ok(chunk)))
            }
            Poll::Ready(Some(Err(_e))) => Poll::Ready(Some(Err(io::Error::other(
                DownloadError::DownloadFailed(self.byte_count),
            )))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}
