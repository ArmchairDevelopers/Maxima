use log::{info, warn, debug, error};

use crate::{interact_thread, DemoEguiApp, GameDetailsWrapper, GameDetails, GameUIImagesWrapper, GameUIImages};

pub fn frontend_processor(app: &mut DemoEguiApp, ctx: &egui::Context) {
    if let Ok(rcv) = app.backend.rx.try_recv() {
        match rcv {
            interact_thread::MaximaLibResponse::LoginResponse(res) => {
                info!("Got something");
                if res.success {
                    app.logged_in = true;
                    info!("Logged in as {}!", &res.description);
                    app.user_name = res.description.clone();
                    app.backend
                        .tx
                        .send(interact_thread::MaximaLibRequest::GetGamesRequest)
                        .unwrap();
                } else {
                    warn!("Login failed.");
                    app.in_progress_credential_status = res.description
                }
            }
            interact_thread::MaximaLibResponse::GameInfoResponse(res) => {
                app.games.push(res.game);
                ctx.request_repaint(); // Run this loop once more, just to see if any games got lost
            }
            interact_thread::MaximaLibResponse::GameDetailsResponse(res) => {
                for game in &mut app.games {
                    if let Ok(resp) = &res.response {
                        if game.slug == res.slug {
                            game.details = GameDetailsWrapper::Available(GameDetails {
                                time: resp.time,
                                achievements_unlocked: resp.achievements_unlocked,
                                achievements_total: resp.achievements_total,
                                path: resp.path.clone(),
                                system_requirements_min: resp.system_requirements_min.clone(),
                                system_requirements_rec: resp.system_requirements_rec.clone(),
                            });
                        }
                    }
                }
                ctx.request_repaint();
            }
            interact_thread::MaximaLibResponse::GameUIImagesResponse(res) => {
                debug!("Got UIImages back from the interact thread");
                // TODO: fix this
                for game in &mut app.games {
                    if let Ok(resp) = &res.response {
                        if game.slug == res.slug {
                            info!("setting images for {:?}", game.slug);
                            game.images = GameUIImagesWrapper::Available(GameUIImages {
                                hero: resp.hero.to_owned(),
                                logo: resp.logo.to_owned(),
                            });
                        }
                    }
                }
                ctx.request_repaint(); // Run this loop once more, just to see if any games got lost
            }
            interact_thread::MaximaLibResponse::InteractionThreadDiedResponse => {
                error!("interact thread died");
                app.critical_bg_thread_crashed = true;
            }
        }
    }
}
