use cacao::appkit::{App, AppDelegate};
use url::Url;

use crate::run;

pub struct MaximaBootstrapApp {
    rt: tokio::runtime::Handle,
}

impl MaximaBootstrapApp {
    pub fn new(rt: tokio::runtime::Handle) -> Self {
        Self { rt }
    }
}

impl AppDelegate for MaximaBootstrapApp {
    fn open_urls(&self, urls: Vec<Url>) {
        self.rt.spawn(async move {
            let _ = run(&urls.iter().map(|u| u.to_string()).collect::<Vec<String>>()).await;
            App::terminate();
        });
    }
}
