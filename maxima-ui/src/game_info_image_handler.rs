use anyhow::Error;
use egui::Context;
use tokio::fs::File;
use tokio::io;
use std::fs;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;

use std::result::Result::Ok;
use anyhow::{bail, Result};
use egui::TextureId;
use core::slice::SlicePattern;
use log::{debug, error, info};

use crate::ImageLoader;
use crate::UIImage;
use maxima::util::native::maxima_dir;

#[derive(Clone, PartialEq)]
pub enum GameImageType {
  Hero,
  Logo,
}

#[derive(Clone)]
struct ImageRequest {
  game_slug : String,
  image_type : GameImageType,
  _fs_path : Option<String>,
  url : Option<String>,
}

pub struct ImageResponse {
  pub game_slug : String,
  pub image_type : GameImageType,
  pub image : Arc<UIImage>,
}

pub struct GameImageHandler {
  pub rx : Receiver<ImageResponse>,
  tx : Sender<ImageRequest>,
  requests : Vec<ImageRequest>,
  loader_thread : tokio::task::JoinHandle<()>
}

pub async fn load_uiimage(slug: String, diff: GameImageType, url: Option<String>, ctx: Context) -> Result<UIImage>{
  let cache_folder = maxima_dir().unwrap().join("cache/ui/images").join(&slug);
  let file_name = match diff {
    GameImageType::Hero => cache_folder.join("hero.jpg"),
    GameImageType::Logo => cache_folder.join("logo.png"),
  };

  if !fs::metadata(&cache_folder).is_ok() { // folder is missing
    let res = fs::create_dir_all(&cache_folder);
    if res.is_err() {
      error!("Failed to create directory {:?}", &cache_folder);
    }
  }
  if !fs::metadata(&file_name).is_ok() { //image hasn't been cached yet
    if let Some(img_url) = url {
      info!("Downloading image at {:?}", img_url);
      let result = reqwest::get(&img_url).await;
      if let Ok(response) = result {
        if let Ok(body) = response.bytes().await {
          if let Ok(mut file) = File::create(&file_name).await {
            let copy_result = io::copy(&mut body.as_slice(), &mut file).await;
            if copy_result.is_ok() {
              debug!("Copied file!")
            } else {
              error!("Failed to copy file! Reason: {:?}", copy_result.err())
            }
          } else {
            error!("Failed to create {:?}", &file_name);
          }
        }
      } else {
        error!("Failed to download {}! Reason: {:?}", &img_url, &result);
        
      }
    }
  }
  let fs_load = ImageLoader::load_from_fs(&file_name.to_str().unwrap());
  if fs_load.is_ok() {
    let img = fs_load?;
    Ok(UIImage {
      renderable: img.texture_id(&ctx),
      size: img.size_vec2(),
      retained: img.into(),
    })
  } else {
    bail!("could not load from FS")
  }
}