use anyhow::Result;
use log::info;
use reqwest::Client;

use super::zip::{ZipFile, ZipFileEntry};

pub struct ZipDownloadRequest {
    _entries: Vec<ZipFileEntry>,
}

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

    pub async fn download_single_file(&self, entry: &ZipFileEntry) -> Result<Vec<u8>> {
        let offset = entry.data_offset();
        info!("Type: {:?}", entry.compression_type());
        let range = format!("bytes={}-{}", offset, offset + entry.compressed_size());
        let data = self
            .client
            .get(&self.url)
            .header("range", range)
            .send()
            .await?;

        let compressed = data.bytes().await?;

        let mut decompressed = Vec::new();
        let mut decompressor = flate2::Decompress::new(false);
        let status = decompressor.decompress(
            &compressed,
            &mut decompressed,
            flate2::FlushDecompress::Finish,
        )?;
        info!("Status: {:?}", status);
        info!(
            "In: {} \t Out: {}",
            decompressor.total_in(),
            decompressor.total_out()
        );

        Ok(decompressed)
    }
}
