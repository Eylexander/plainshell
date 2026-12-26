//! Keeps one encrypted vault for each account, and gives it to the computers that belong to it. It
//! cannot read them: it never gets a password, or a key that came from one.

use std::{
    env,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::Router;
use plainshell_sync::protocol::SignUp;
use tokio::{net::TcpListener, sync::oneshot, task::JoinHandle};

mod api;
mod limits;
mod store;

pub use store::{Account, Store};

/// Says what time it is, in seconds since 1970.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Clone)]
pub struct Config {
    pub listen: SocketAddr,
    /// The folder with the database.
    pub data: PathBuf,
    pub sign_up: SignUp,
    /// Whether every request comes through a proxy that says who really asks. Without one, anybody
    /// could claim to be someone else.
    pub trust_proxy: bool,
    /// The largest vault, in bytes.
    pub vault_limit: usize,
    pub max_accounts: u32,
    pub clock: Clock,
}

impl Config {
    /// The usual settings.
    pub fn new(data: PathBuf) -> Self {
        Self {
            listen: ([127, 0, 0, 1], 8470).into(),
            data,
            sign_up: SignUp::Invitation,
            trust_proxy: false,
            vault_limit: 5 * 1024 * 1024,
            max_accounts: 1000,
            clock: Arc::new(now),
        }
    }

    /// The settings from environment variables. Gives a message for the owner if one is wrong.
    pub fn from_env() -> Result<Self, String> {
        Self::read(|name| env::var(name).ok())
    }

    pub fn read(find: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        fn set<T>(
            find: impl Fn(&str) -> Option<String>,
            name: &str,
            to: &mut T,
            allowed: &str,
            parse: impl Fn(&str) -> Option<T>,
        ) -> Result<(), String> {
            let name = format!("PLAINSHELL_SERVER_{name}");
            if let Some(text) = find(&name) {
                *to = parse(&text)
                    .ok_or_else(|| format!("{name} is \u{201c}{text}\u{201d}. Use {allowed}."))?;
            }
            Ok(())
        }
        let mut config = Self::new("data".into());
        set(
            &find,
            "LISTEN",
            &mut config.listen,
            "an address and a port, such as 0.0.0.0:8470",
            |text| text.parse().ok(),
        )?;
        set(
            &find,
            "DATA",
            &mut config.data,
            "the path of a folder",
            |text| (!text.is_empty()).then(|| text.into()),
        )?;
        set(
            &find,
            "SIGN_UP",
            &mut config.sign_up,
            "closed, invitation or open",
            |text| match text {
                "closed" => Some(SignUp::Closed),
                "invitation" => Some(SignUp::Invitation),
                "open" => Some(SignUp::Open),
                _ => None,
            },
        )?;
        set(
            &find,
            "TRUST_PROXY",
            &mut config.trust_proxy,
            "true or false",
            |text| text.parse().ok(),
        )?;
        set(
            &find,
            "VAULT_LIMIT",
            &mut config.vault_limit,
            "a number of bytes",
            |text| text.parse().ok(),
        )?;
        set(
            &find,
            "MAX_ACCOUNTS",
            &mut config.max_accounts,
            "a number",
            |text| text.parse().ok(),
        )?;
        Ok(config)
    }
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The database could not be used: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("A newer version of the server has used this database.")]
    Newer,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// A server that runs until this is dropped.
pub struct Running {
    pub address: SocketAddr,
    /// Closing this tells the server to stop.
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
    store: Arc<Store>,
}

impl Running {
    /// Waits until the requests that are being answered are done, and closes the database.
    pub async fn stop(self) {
        drop(self.stop);
        // It only fails if the server is gone already.
        let _ = self.task.await;
        self.store.close();
    }
}

pub async fn start(config: Config) -> Result<Running, Error> {
    let store = Arc::new(Store::open(&config.data, config.clock.clone())?);
    let listener = TcpListener::bind(config.listen).await?;
    let address = listener.local_addr()?;
    let routes: Router = api::routes(config, store.clone());
    let service = routes.into_make_service_with_connect_info::<SocketAddr>();
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let serving = axum::serve(listener, service).with_graceful_shutdown(async {
            let _ = stopped.await;
        });
        let _ = serving.await;
    });
    Ok(Running {
        address,
        stop,
        task,
        store,
    })
}
