use cacao::appkit::{App, AppDelegate};
use url::Url;

use crate::{print_result, run};

pub struct MaximaBootstrapApp {
    rt: tokio::runtime::Handle,
}

impl MaximaBootstrapApp {
    pub fn new(rt: tokio::runtime::Handle) -> Self {
        Self { rt }
    }
}

impl AppDelegate for MaximaBootstrapApp {
    fn did_finish_launching(&self) {
        self.rt.spawn(async {
            let args: Vec<String> = std::env::args().collect();

            let result = run(&args[1..]).await;
            print_result(args, &result);

            if let Ok(true) = result {
                App::terminate();
            }
        });
    }

    fn open_urls(&self, urls: Vec<Url>) {
        self.rt.spawn(async move {
            let _ = run(&urls.iter().map(|u| u.to_string()).collect::<Vec<String>>()).await;
            App::terminate();
        });
    }
}
