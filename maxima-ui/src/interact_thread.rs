use anyhow::{Ok, Result};
use egui::{vec2, Context};
use log::{debug, error, info};
use tokio::sync::Mutex;

use std::{
    any::Any,
    fs, panic,
    sync::{
        mpsc::{Receiver, Sender},
        Arc,
    },
    vec::Vec,
};

use maxima::core::auth::nucleus_connect_token;
use maxima::{
    core::{
        auth::{context::AuthContext, execute_auth_exchange, login},
        clients::JUNO_PC_CLIENT_ID,
        concurrency::execute_batch_concurrent,
        launch,
        service_layer::{
            ServiceGame, ServiceGameImagesRequestBuilder, ServiceGameSystemRequirements,
            ServiceGameSystemRequirementsBuilder, ServiceGameSystemRequirementsRequestBuilder,
            ServiceLayerGraphQLRequest, ServiceSystemRequirements, SERVICE_REQUEST_GAMEIMAGES,
            SERVICE_REQUEST_GAMESYSTEMREQUIREMENTS,
        },
        Maxima,
    },
    util::native::{maxima_dir, take_foreground_focus},
};

use crate::{
    game_info_image_handler::{load_uiimage, GameImageType},
    GameDetails, GameDetailsWrapper, GameInfo, GameUIImages, GameUIImagesWrapper, UIImage,
};

pub struct InteractThreadLoginResponse {
    pub success: bool,
    pub description: String,
}

pub struct InteractThreadGameListResponse {
    pub game: GameInfo,
    pub idx: usize,   // what game out of the total is this
    pub total: usize, // total games
}

pub struct InteractThreadGameDetailsResponse {
    pub slug: String,
    pub response: Result<GameDetails>,
}

pub struct InteractThreadGameUIImagesResponse {
    pub slug: String,
    pub response: Result<GameUIImages>,
}

pub enum MaximaLibRequest {
    LoginRequestOauth,
    LoginRequestUserPass(String, String),
    GetGamesRequest,
    GetGamesRequestLegacy,
    GetGameImagesRequest(String),
    GetGameDetailsRequest(String),
    StartGameRequest(String),
    BitchesRequest,
    ShutdownRequest,
}

pub enum MaximaLibResponse {
    LoginResponse(InteractThreadLoginResponse),
    GameInfoResponse(InteractThreadGameListResponse),
    GameDetailsResponse(InteractThreadGameDetailsResponse),
    GameUIImagesResponse(InteractThreadGameUIImagesResponse),
    InteractionThreadDiedResponse,
}

pub struct MaximaThread {
    pub rx: Receiver<MaximaLibResponse>,
    pub tx: Sender<MaximaLibRequest>,
}

impl MaximaThread {
    pub fn new(ctx: &Context) -> Self {
        let (tx0, rx1) = std::sync::mpsc::channel();
        let (tx1, rx0) = std::sync::mpsc::channel();
        let context = ctx.clone();
        tokio::task::spawn(async move {
            let die_fallback_transmittter = tx1.clone();
            //panic::set_hook(Box::new( |_| {}));
            let result = MaximaThread::run(rx1, tx1, &context).await;
            if result.is_err() {
                let _ = die_fallback_transmittter
                    .send(MaximaLibResponse::InteractionThreadDiedResponse);
                panic!("Interact thread failed! {}", result.err().unwrap());
            } else {
                info!("Interact thread shut down")
            }
        });

        Self { rx: rx0, tx: tx0 }
    }

    async fn run(
        rx1: Receiver<MaximaLibRequest>,
        tx1: Sender<MaximaLibResponse>,
        ctx: &Context,
    ) -> Result<()> {
        let maxima_arc: Arc<Mutex<Maxima>> = Maxima::new()?;

        {
            let maxima = maxima_arc.lock().await;
            if maxima.start_lsx(maxima_arc.clone()).await.is_ok() {
                info!("LSX started");
            } else {
                info!("LSX failed to start!");
            }

            let mut auth_storage = maxima.auth_storage().lock().await;
            let logged_in = auth_storage.logged_in().await?;
            if logged_in {
                drop(auth_storage);

                let user = maxima.local_user().await?;
                let lmessage = MaximaLibResponse::LoginResponse(InteractThreadLoginResponse {
                    success: true,
                    description: user.player().as_ref().unwrap().display_name().to_owned(),
                });

                tx1.send(lmessage)?;
            }
        }

        'outer: loop {
            let request = rx1.recv()?;
            match request {
                MaximaLibRequest::LoginRequestOauth => {
                    let maxima = maxima_arc.lock().await;

                    {
                        let mut auth_storage = maxima.auth_storage().lock().await;
                        let mut context = AuthContext::new()?;
                        login::begin_oauth_login_flow(&mut context).await?;
                        let token_res = nucleus_connect_token(&context).await?;
                        auth_storage.add_account(&token_res).await?;
                    }

                    let user = maxima.local_user().await?;
                    let lmessage = MaximaLibResponse::LoginResponse(InteractThreadLoginResponse {
                        success: true,
                        description: user.player().as_ref().unwrap().display_name().to_owned(),
                    });

                    tx1.send(lmessage)?;

                    take_foreground_focus().unwrap();
                    egui::Context::request_repaint(&ctx);
                }
                MaximaLibRequest::LoginRequestUserPass(user, pass) => {
                    let maxima = maxima_arc.lock().await;

                    {
                        let login_result =
                            maxima::core::auth::login::manual_login(&user, &pass).await;
                        if login_result.is_err() {
                            let lmessage =
                                MaximaLibResponse::LoginResponse(InteractThreadLoginResponse {
                                    success: false,
                                    description: {
                                        if let Some(e) = login_result.err() {
                                            e.to_string()
                                        } else {
                                            "Failed for an unknown reason".to_string()
                                        }
                                    },
                                });

                            tx1.send(lmessage)?;
                            continue;
                        }

                        let mut auth_context = AuthContext::new()?;
                        auth_context.set_access_token(&login_result.unwrap());
                        let code =
                            execute_auth_exchange(&auth_context, JUNO_PC_CLIENT_ID, "code").await?;
                        auth_context.set_code(&code);

                        if auth_context.code().is_none() {
                            let lmessage =
                                MaximaLibResponse::LoginResponse(InteractThreadLoginResponse {
                                    success: false,
                                    description: "Failed for an unknown reason".to_string(),
                                });
                            tx1.send(lmessage)?;
                            continue;
                        }

                        let token_res = nucleus_connect_token(&auth_context).await;

                        if token_res.is_err() {
                            let lmessage =
                                MaximaLibResponse::LoginResponse(InteractThreadLoginResponse {
                                    success: false,
                                    description: token_res.err().unwrap().to_string(),
                                });
                            tx1.send(lmessage)?;
                            continue;
                        }

                        {
                            let mut auth_storage = maxima.auth_storage().lock().await;
                            auth_storage.add_account(&token_res.unwrap()).await?;
                        }

                        let user = maxima.local_user().await?;
                        let lmessage =
                            MaximaLibResponse::LoginResponse(InteractThreadLoginResponse {
                                success: true,
                                description: user
                                    .player()
                                    .as_ref()
                                    .unwrap()
                                    .display_name()
                                    .to_owned(),
                            });
                        info!("Successfully logged in with username/password");
                        tx1.send(lmessage)?;
                    }
                    egui::Context::request_repaint(&ctx);
                }
                MaximaLibRequest::GetGamesRequest => {
                    debug!("recieved request to load games");
                    let maxima = maxima_arc.lock().await;
                    let logged_in = maxima.auth_storage().lock().await.current().is_some();
                    if !logged_in {
                        info!("Ignoring request to load games, not logged in.");
                        continue;
                    }

                    let owned_games = maxima.owned_games(1).await.unwrap();
                    if let Some(games) = owned_games.owned_game_products() {
                        for game in games.items() {
                            let game_info = GameInfo {
                                slug: game.product().game_slug().clone(),
                                offer: game.origin_offer_id().clone(),
                                name: game.product().name().clone(),
                                images: GameUIImagesWrapper::Unloaded,
                                details: GameDetailsWrapper::Unloaded,
                            };
                            let res = MaximaLibResponse::GameInfoResponse(
                                InteractThreadGameListResponse {
                                    game: game_info,
                                    idx: 0,
                                    total: *games.total_count() as usize,
                                },
                            );
                            tx1.send(res)?;

                            egui::Context::request_repaint(&ctx);
                        }
                    }
                }
                MaximaLibRequest::GetGamesRequestLegacy => { /*
                     debug!("recieved legacy request to load games");
                     let maxima = maxima_arc.lock().await;
                     let logged_in = maxima.auth_storage().lock().await.current().is_some();
                     if !logged_in {
                         info!("Ignoring request to load games, not logged in.");
                         continue;
                     }

                     let owned_games = maxima.owned_games(1).await.unwrap();
                     debug!("{:?}", owned_games);
                     if let Some(games_list) = owned_games.owned_game_products() {
                         for game in games_list.items() {
                             let slug = game.product().game_slug();
                             let game_hero = maxima_dir().unwrap().join("cache/ui/images/").join(&slug).join("hero.jpg");
                             let game_logo = maxima_dir().unwrap().join("cache/ui/images/").join(&slug).join("logo.png");
                             if true {
                                 let has_hero = fs::metadata(&game_hero).is_ok();
                                 let has_logo = fs::metadata(&game_logo).is_ok();
                                 let images: Option<ServiceGame> = // TODO: make it a result
                                     if
                                         !has_hero
                                     || !has_logo
                                     { //game hasn't been cached yet
                                         // TODO: image downloading
                                         maxima.service_layer().request(SERVICE_REQUEST_GAMEIMAGES, ServiceGameImagesRequestBuilder::default().should_fetch_context_image(!has_logo).should_fetch_backdrop_images(!has_hero).game_slug(game.product().game_slug().clone()).locale(maxima.locale().short_str().to_owned()).build()?).await?
                                     } else { None };
                             //maxima.service_layer().request(SERVICE_REQUEST_GAMESYSTEMREQUIREMENTS, variables)

                             // TODO:: there's probably a cleaner way to do this
                             debug!("jank ass shit incoming frfrfrfrfrfrfrfr");

                             let logo_url_option: Option<String> =
                             if let Some(img) = &images {
                                 if let Some(logos) = &img.primary_logo() {
                                     if let Some(largest_logo) = &logos.largest_image() {
                                         Some(largest_logo.path().clone())
                                     } else {
                                         error!("Failed to get largest ServiceImage logo for {}", &slug);
                                         None
                                     }
                                 } else {
                                     error!("Failed to get ServiceImageRendition logos for {}", &slug);
                                     None
                                 }
                             } else {
                                 // There used to be an error here, however the only way to get here is if the game's assets are already cached
                                 None
                             };

                             let game_logo: Option<Arc<UIImage>> =
                             if let Some(logo_url) = logo_url_option {
                                 debug!("sending GameImage struct for {}", &slug);
                                 Some(UIImage {
                                     retained: None,
                                     renderable: None,
                                     size: vec2(0.0, 0.0)
                                 }.into())
                             } else if has_logo {
                                 // override, we don't ask EA for the logo if we have it on disk, but that creates a condition where we tell the UI we don't have it, but what we mean is we didn't look for it on EA's servers
                                 Some(UIImage {
                                     retained: None,
                                     renderable: None,
                                     size: vec2(0.0, 0.0)
                                 }.into())
                             } else {
                                 None
                             };

                                 let game = GameInfo {
                                     slug: game.product().game_slug().clone(),
                                     name: game.product().name().clone(),
                                     offer: game.origin_offer_id().clone(),
                                     details_available: true,
                                     //icon: None,
                                     icon_renderable: None,
                                     hero: GameImage {
                                         retained: None,
                                         renderable: None,
                                         _fs_path: game_hero.to_str().unwrap().to_string().clone(),
                                         url: if let Some(img) = &images {
                                             if let Some(pack) = &img.key_art() {
                                                 if let Some(img) = &pack.aspect_2x1_image() {
                                                     info!("Setting hero path for {} to {:?}", &slug, img.path().clone());
                                                     img.path().clone()
                                                 } else if let Some(img) = &pack.aspect_16x9_image() {
                                                     info!("Setting hero path for {} to {:?}", &slug, img.path().clone());
                                                     img.path().clone()
                                                 } else if let Some(img) = &pack.largest_image() {
                                                     info!("Setting hero path for {} to {:?}", &slug, img.path().clone());
                                                     img.path().clone()
                                                 } else {
                                                     error!("Failed to get hero path for {}", &slug);
                                                     String::new()
                                                 }
                                             } else {
                                                 error!("Failed to get pack art for {}", &slug);
                                                 String::new()
                                             }
                                         } else {
                                             error!("Failed to get pack art image container for {}", &slug);
                                             String::new()
                                         },
                                         size: vec2(0.0, 0.0)
                                     }.into(),
                                     logo: game_logo,
                                     time: 0,
                                     achievements_unlocked: 0,
                                     achievements_total: 0,
                                     //installed: false,
                                     path: String::new(),
                                     //mods: None,
                                     //tab: crate::GameInfoTab::Achievements
                                     system_requirements_min: "*OS:* Windows 10\n".to_string(),
                                     system_requirements_rec: "*OS:* Arch Linux\n".to_string(),
                                     images: todo!(),
                                     details: todo!(),
                                 };

                                 let res = MaximaLibResponse::GameInfoResponse(
                                     InteractThreadGameListResponse {
                                         game,
                                         idx: 0,
                                         total: *games_list.total_count() as usize,
                                     },
                                 );
                                 tx1.send(res)?;

                                 egui::Context::request_repaint(&ctx);
                             }
                         }
                     }*/
                }
                MaximaLibRequest::GetGameImagesRequest(slug) => {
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
                    let channel = tx1.clone();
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
                            let res = MaximaLibResponse::GameUIImagesResponse(
                                InteractThreadGameUIImagesResponse {
                                    slug: slug.clone(),
                                    response: Ok(GameUIImages {
                                        logo: if is_logo {
                                            Some(logo.expect("no logo").into())
                                        } else {
                                            None
                                        },
                                        hero: hero.expect("no hero").into(),
                                    }),
                                },
                            );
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
                }
                MaximaLibRequest::GetGameDetailsRequest(slug) => {
                    let maxima = maxima_arc.lock().await;

                    let yeah = maxima.service_layer().request(
                        SERVICE_REQUEST_GAMESYSTEMREQUIREMENTS,
                        ServiceGameSystemRequirementsRequestBuilder::default()
                            .slug(slug.clone())
                            .locale(maxima.locale().short_str().to_owned())
                            .build()?,
                    );
                    let yeah: ServiceGameSystemRequirements = yeah.await?;

                    //TODO: parse async

                    let mut min = yeah.system_requirements()[0]
                        .minimum()
                        .to_string()
                        .replace("\n", "")
                        .replace("*", "\\*")
                        .replace("<br>", "\n")
                        .replace("<b>", "*")
                        .replace("</b>", "*")
                        .replace("<span style=\"font-size: small;\">", "") // WE DO NOT CARE 🗣️
                        .replace("</span>", "")
                        .replace("&nbsp;", " ")
                        .replace("\\", "");
                    let mut rec = yeah.system_requirements()[0]
                        .recommended()
                        .to_string()
                        .replace("\n", "")
                        .replace("*", "\\*")
                        .replace("<br>", "\n")
                        .replace("<b>", "*")
                        .replace("</b>", "*")
                        .replace("<span style=\"font-size: small;\">", "")
                        .replace("</span>", "")
                        .replace("&nbsp;", " ")
                        .replace("\\", "");

                    let mut idx: usize = 0; // link corrector for min
                    while min.len() > idx
                        && min[idx..].find("<a href=\"").is_some()
                        && min[idx..].find("\">").is_some()
                    {
                        let reff = min[idx..].to_string();

                        let beglink = reff.find("<a href=\"").expect("welp") + 9;
                        let endlink = reff[beglink..].find("\"").expect("welp") + beglink;
                        let begtext = reff[endlink..].find("\">").expect("welp") + endlink + 2;
                        let endtext = reff[begtext..].find("</a>").expect("welp") + begtext;

                        let modlink: String = "[".to_string()
                            + &reff[begtext..endtext].to_string()
                            + "]("
                            + &reff[beglink..endlink].to_string()
                            + ")";
                        min = min[..idx + (beglink - 9)].to_string()
                            + &modlink
                            + &min[idx + endtext + 4..].to_string();

                        idx += (beglink - 9) + (modlink.len());
                    }
                    idx = 0; // image removal for min
                    while min.len() > idx
                        && min[idx..].find("<img").is_some()
                        && min[idx..].find(">").is_some()
                    {
                        let reff = min[idx..].to_string();

                        let begimg = reff.find("<img").expect("welp") + 4;
                        let endimg = reff[begimg..].find(">").expect("welp") + begimg;

                        min = min[..idx + (begimg - 4)].to_string()
                            + &min[idx + endimg + 1..].to_string();

                        idx += (begimg - 4);
                    }
                    idx = 0; // link corrector for rec
                    while rec.len() > idx
                        && rec[idx..].find("<a href=\"").is_some()
                        && rec[idx..].find("\">").is_some()
                    {
                        let reff = rec[idx..].to_string();

                        let beglink = reff.find("<a href=\"").expect("welp") + 9;
                        let endlink = reff[beglink..].find("\"").expect("welp") + beglink;
                        let begtext = reff[endlink..].find("\">").expect("welp") + endlink + 2;
                        let endtext = reff[begtext..].find("</a>").expect("welp") + begtext;

                        let modlink: String = "[".to_string()
                            + &reff[begtext..endtext].to_string()
                            + "]("
                            + &reff[beglink..endlink].to_string()
                            + ")";
                        rec = rec[..idx + (beglink - 9)].to_string()
                            + &modlink
                            + &rec[idx + endtext + 4..].to_string();

                        idx += (beglink - 9) + (modlink.len());
                    }
                    idx = 0; // image removal for rec
                    while min.len() > idx
                        && min[idx..].find("<img").is_some()
                        && min[idx..].find(">").is_some()
                    {
                        let reff = min[idx..].to_string();

                        let begimg = reff.find("<img").expect("welp") + 4;
                        let endimg = reff[begimg..].find(">").expect("welp") + begimg;

                        min = min[..idx + (begimg - 4)].to_string()
                            + &min[idx + endimg + 1..].to_string();

                        idx += begimg - 4;
                    }

                    min = min
                        .replace("/", "\\/") // links are caught in the crossfire of this, but clicking them still leads to where they shouold
                        .replace("<i>", "/")
                        .replace("<\\/i>", "/");

                    rec = rec
                        .replace("/", "\\/")
                        .replace("<i>", "/")
                        .replace("<\\/i>", "/");

                    let res =
                        MaximaLibResponse::GameDetailsResponse(InteractThreadGameDetailsResponse {
                            slug: slug.clone(),
                            response: Ok(GameDetails {
                                time: 0,
                                achievements_unlocked: 0,
                                achievements_total: 12,
                                path: String::new(),
                                system_requirements_min: min,
                                system_requirements_rec: rec,
                            }),
                        });
                    let _ = tx1.send(res);
                    egui::Context::request_repaint(&ctx);
                }
                MaximaLibRequest::StartGameRequest(offer_id) => {
                    let maxima = maxima_arc.lock().await;
                    let logged_in = maxima.auth_storage().lock().await.current().is_some();
                    if !logged_in {
                        info!("Ignoring request to start game, not logged in.");
                        continue;
                    }

                    debug!("got request to start game {:?}", offer_id);
                    let maybe_path: Option<String> = if offer_id.eq("Origin.OFR.50.0001456") {
                        Some(
                            "/home/headass/.local/share/Steam/steamapps/common/Titanfall2/Titanfall2.exe"
                                .to_owned(),
                        )
                    } else if offer_id.eq("Origin.OFR.50.0000739") {
                        Some(
                            "H:\\SteamLibrary\\steamapps\\common\\Titanfall\\Titanfall.exe"
                                .to_owned(),
                        )
                    } else if offer_id.eq("Origin.OFR.50.0004976") {
                        Some(
                            "/kronos/Games/Steam/steamapps/common/Excalibur/NeedForSpeedUnbound.exe"
                                .to_owned(),
                        )
                    } else if offer_id.eq("Origin.OFR.50.0002688") {
                        Some("/kronos/Games/Oregon/Anthem/Anthem.exe".to_owned())
                    } else if offer_id.eq("Origin.OFR.50.0002148") {
                        Some(
                            "/home/battledash/games/battlefront/starwarsbattlefrontii.exe"
                                .to_owned(),
                        )
                    } else if offer_id.eq("OFB-EAST:109552314") {
                        Some(
                            "/kronos/Games/Steam/steamapps/common/Battlefield 4/bf4.exe".to_owned(),
                        )
                    } else {
                        None
                    };
                    let maybe_args: Vec<String> = if offer_id.eq("Origin.OFR.50.0001456") {
                        vec!["-windowed".to_string(), "-novid".to_string()]
                    } else if offer_id.eq("Origin.OFR.50.0000739") {
                        vec!["-windowed".to_string(), "-novid".to_string()]
                    } else {
                        vec![]
                    };

                    drop(maxima);
                    let result =
                        launch::start_game(&offer_id, maybe_path, maybe_args, maxima_arc.clone())
                            .await;
                    if result.is_err() {
                        error!("Failed to start game! Reason: {}", result.err().unwrap());
                    }
                }
                MaximaLibRequest::BitchesRequest => {
                    info!("———————————No bitches?————————");
                    info!("⠀⣞⢽⢪⢣⢣⢣⢫⡺⡵⣝⡮⣗⢷⢽⢽⢽⣮⡷⡽⣜⣜⢮⢺⣜⢷⢽⢝⡽⣝");
                    info!("⠸⡸⠜⠕⠕⠁⢁⢇⢏⢽⢺⣪⡳⡝⣎⣏⢯⢞⡿⣟⣷⣳⢯⡷⣽⢽⢯⣳⣫⠇");
                    info!("⠀⠀⢀⢀⢄⢬⢪⡪⡎⣆⡈⠚⠜⠕⠇⠗⠝⢕⢯⢫⣞⣯⣿⣻⡽⣏⢗⣗⠏⠀");
                    info!("⠀⠪⡪⡪⣪⢪⢺⢸⢢⢓⢆⢤⢀⠀⠀⠀⠀⠈⢊⢞⡾⣿⡯⣏⢮⠷⠁⠀⠀⠀");
                    info!("⠀⠀⠀⠈⠊⠆⡃⠕⢕⢇⢇⢇⢇⢇⢏⢎⢎⢆⢄⠀⢑⣽⣿⢝⠲⠉⠀⠀⠀⠀");
                    info!("⠀⠀⠀⠀⠀⡿⠂⠠⠀⡇⢇⠕⢈⣀⠀⠁⠡⠣⡣⡫⣂⣿⠯⢪⠰⠂⠀⠀⠀⠀");
                    info!("⠀⠀⠀⠀⡦⡙⡂⢀⢤⢣⠣⡈⣾⡃⠠⠄⠀⡄⢱⣌⣶⢏⢊⠂⠀⠀⠀⠀⠀⠀");
                    info!("⠀⠀⠀⠀⢝⡲⣜⡮⡏⢎⢌⢂⠙⠢⠐⢀⢘⢵⣽⣿⡿⠁⠁⠀⠀⠀⠀⠀⠀⠀");
                    info!("⠀⠀⠀⠀⠨⣺⡺⡕⡕⡱⡑⡆⡕⡅⡕⡜⡼⢽⡻⠏⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀");
                    info!("⠀⠀⠀⠀⣼⣳⣫⣾⣵⣗⡵⡱⡡⢣⢑⢕⢜⢕⡝⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀");
                    info!("⠀⠀⠀⣴⣿⣾⣿⣿⣿⡿⡽⡑⢌⠪⡢⡣⣣⡟⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀");
                    info!("⠀⠀⠀⡟⡾⣿⢿⢿⢵⣽⣾⣼⣘⢸⢸⣞⡟⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀");
                    info!("⠀⠀⠀⠀⠁⠇⠡⠩⡫⢿⣝⡻⡮⣒⢽⠋⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀");
                    info!("————————————————————————————-—");
                }
                MaximaLibRequest::ShutdownRequest => break 'outer Ok(()),
            }
        }
    }
}
