use std::{
    fs::{self, File},
    io,
    path::Path,
    process::ExitCode,
    time::Duration,
};

use plainshell_server::{Config, Store, start};
use plainshell_sync::protocol::account_name;

const HELP: &str = "\
Keeps the encrypted vaults of Plainshell in sync.

  plainshell-server                Runs the server
  plainshell-server invite         Makes a code that someone can create an account with
  plainshell-server accounts       Lists the accounts
  plainshell-server remove NAME    Deletes an account
  plainshell-server backup FILE    Copies the database into a new file, or prints it for -

All of them work while the server runs. The settings are environment variables. See
https://github.com/Eylexander/plainshell/blob/main/docs/server.md";

/// How long requests may take to finish when the server is told to stop.
const PATIENCE: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(arguments: &[&str]) -> Result<(), String> {
    if let ["help" | "--help" | "-h"] = arguments {
        println!("{HELP}");
        return Ok(());
    }
    let config = Config::from_env()?;
    let store = || Store::open(&config.data, config.clock.clone()).map_err(text);
    match arguments {
        [] | ["serve"] => return serve(config),
        ["invite"] => {
            println!("{}", store()?.invite().map_err(text)?);
            println!("Works once, for 7 days.");
        }
        ["accounts"] => {
            let now = (config.clock)();
            for account in store()?.accounts().map_err(text)? {
                let days = account
                    .seen
                    .map(|seen| now.saturating_sub(seen) / (24 * 60 * 60));
                let seen = match days {
                    None => "never".into(),
                    Some(0) => "within a day".into(),
                    Some(days) => format!("{days} days ago"),
                };
                let size = account.size.div_ceil(1024);
                println!(
                    "{:32}  {size} KB, {} computers, last seen {seen}",
                    account.name, account.computers
                );
            }
        }
        ["remove", name] => {
            let name = account_name(name).unwrap_or_default();
            if !store()?.remove(&name).map_err(text)? {
                return Err("There is no such account.".into());
            }
        }
        ["backup", "-"] => print_backup(&store()?, &config.data)?,
        ["backup", file] => store()?.backup(Path::new(file)).map_err(text)?,
        _ => return Err(HELP.into()),
    }
    Ok(())
}

fn print_backup(store: &Store, data: &Path) -> Result<(), String> {
    let copy = data.join(format!("backup-{}", std::process::id()));
    let result = store.backup(&copy).map_err(text).and_then(|()| {
        let mut file = File::open(&copy).map_err(|error| error.to_string())?;
        io::copy(&mut file, &mut io::stdout().lock())
            .map(drop)
            .map_err(|error| error.to_string())
    });
    fs::remove_file(&copy)
        .map_err(|error| error.to_string())
        .and(result)
}

fn text(error: plainshell_server::Error) -> String {
    error.to_string()
}

#[tokio::main]
async fn serve(config: Config) -> Result<(), String> {
    let running = start(config).await.map_err(text)?;
    println!("Listening on {}", running.address);
    told_to_stop().await.map_err(|error| error.to_string())?;
    // What takes longer is cut off. The database does not mind.
    let _ = tokio::time::timeout(PATIENCE, running.stop()).await;
    Ok(())
}

async fn told_to_stop() -> std::io::Result<()> {
    let control_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        // What Docker and systemd send.
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            result = control_c => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    control_c.await
}
