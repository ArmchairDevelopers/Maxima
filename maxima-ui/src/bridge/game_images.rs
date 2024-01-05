use anyhow::{Ok, Result};
use egui::Context;
use log::{debug, error};
use maxima::{
    core::{
        service_layer::{ServiceGame, ServiceGameImagesRequestBuilder, SERVICE_REQUEST_GAMEIMAGES},
        Maxima,
    },
    util::native::maxima_dir,
};
use std::{
    fs,
    sync::{mpsc::Sender, Arc},
};
use tokio::sync::Mutex;

use crate::{
    game_info_image_handler::{load_uiimage, GameImageType},
    interact_thread::{InteractThreadGameUIImagesResponse, MaximaLibResponse},
    GameUIImages,
};

pub async fn game_images_request(
    maxima_arc: Arc<Mutex<Maxima>>,
    slug: String,
    channel: Sender<MaximaLibResponse>,
    ctx: &Context,
) -> Result<()> {
    debug!("got request to load game images for {:?}", slug);
    let game_hero = maxima_dir()
        .unwrap()
        .join("cache/ui/images/")
        .join(&slug)
        .join("hero.jpg");
    let game_logo = maxima_dir()
        .unwrap()
        .join("cache/ui/images/")
        .join(&slug)
        .join("logo.png");
    let has_hero = fs::metadata(&game_hero).is_ok();
    let has_logo = fs::metadata(&game_logo).is_ok();
    let images: Option<ServiceGame> = // TODO: make it a result
                        if !has_hero || !has_logo { //game hasn't been cached yet
                            let maxima = maxima_arc.lock().await;
                            maxima.service_layer().request(SERVICE_REQUEST_GAMEIMAGES, ServiceGameImagesRequestBuilder::default().should_fetch_context_image(!has_logo).should_fetch_backdrop_images(!has_hero).game_slug(slug.clone()).locale(maxima.locale().short_str().to_owned()).build()?).await?
                        } else { None };
    let hero_url: Option<String> = if has_hero {
        debug!("Using cached hero image for {:?}", slug);
        None
    } else {
        if let Some(imgs) = &images {
            if let Some(pack) = &imgs.key_art() {
                if let Some(img) = &pack.aspect_2x1_image() {
                    debug!("Setting hero image of {:?} to {:?}", slug, img);
                    Some(img.path().clone())
                } else if let Some(img) = &pack.aspect_16x9_image() {
                    debug!("Setting hero image of {:?} to {:?}", slug, img);
                    Some(img.path().clone())
                } else {
                    error!("Hero image not found for {:?}", slug);
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    };
    let logo_url: Option<String> = if has_logo {
        debug!("Using cached logo for {:?}", slug);
        None
    } else {
        if let Some(imgs) = &images {
            if let Some(logos) = &imgs.primary_logo() {
                if let Some(img) = &logos.largest_image() {
                    debug!("Setting logo of {:?} to {:?}", slug, img);
                    Some(img.path().clone())
                } else {
                    debug!("Logo does not exist for {:?}", slug);
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    };
    let ctx = ctx.clone();
    let is_logo = logo_url.is_some() || has_logo;
    tokio::task::spawn(async move {
        // this looks weird but i was going to flip them anyway, heroes are always bigger, and putting the await inside of the optional logo makes sense
        let hero = load_uiimage(
            slug.clone(),
            GameImageType::Hero,
            if has_hero { None } else { hero_url },
            ctx.clone(),
        );
        let logo = load_uiimage(
            slug.clone(),
            GameImageType::Logo,
            if has_logo { None } else { logo_url },
            ctx.clone(),
        );
        let hero = hero.await;
        let logo = logo.await;

        if hero.is_ok() {
            let res = MaximaLibResponse::GameUIImagesResponse(InteractThreadGameUIImagesResponse {
                slug: slug.clone(),
                response: Ok(GameUIImages {
                    logo: if is_logo {
                        Some(logo.expect("no logo").into())
                    } else {
                        None
                    },
                    hero: hero.expect("no hero").into(),
                }),
            });
            debug!("sending {}'s GameUIImages back to UI", &slug);
            let _ = channel.send(res);
            egui::Context::request_repaint(&ctx);
        } else {
            if !hero.is_ok() {
                error!("hero image not ok");
            }
        }
    });
    tokio::task::yield_now().await; // LMAO
    Ok(())
}
