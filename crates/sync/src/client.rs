//! The app's side. Everything blocks, so call it on a thread where that is fine.

use std::{sync::Arc, time::Duration};

use serde::{Serialize, de::DeserializeOwned};
use ureq::{
    Agent, Body, RequestBuilder,
    http::{Response, StatusCode, Uri},
    tls::{RootCerts, TlsConfig},
    typestate::{WithBody, WithoutBody},
};
use uuid::Uuid;

use crate::protocol::{
    About, Create, Created, Delete, Device, Password, Put, Refusal, Refused, SignIn, SignedIn,
    Start, Started, Stored, account_name,
};

/// More than any server allows.
const ANSWER_LIMIT: u64 = 100 * 1024 * 1024;

/// Messages are shown to the user as they are.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("This is not an address of a server, such as sync.example.com.")]
    Address,
    #[error("The address must start with https://, so that nobody can listen in.")]
    Insecure,
    #[error("The sync server could not be reached: {0}")]
    Connection(String),
    #[error("There is no sync server at this address.")]
    NotASyncServer,
    #[error("The account or the password is not right.")]
    WrongSignIn,
    #[error("This computer was signed out of sync.")]
    SignedOut,
    #[error("This server needs a valid invitation code. Each works once, for a week.")]
    NotInvited,
    #[error("This server does not accept new accounts.")]
    SignUpClosed,
    #[error("Someone has this name already.")]
    NameTaken,
    #[error("Use 3 to 32 letters without accents, digits, dots, hyphens or underscores.")]
    Name,
    #[error("Another computer was faster.")]
    Conflict,
    #[error("Your vault is larger than this server allows.")]
    TooLarge,
    #[error("Too many tries. Wait a while before the next one.")]
    TooManyTries,
    #[error("The sync server answered with error {0}.")]
    Answer(u16),
}

/// A sync server. Cloning it is cheap.
#[derive(Clone, Debug)]
pub struct Server {
    address: String,
    agent: Agent,
}

impl Server {
    /// Checks and completes the address. Asks nothing yet.
    pub fn new(address: &str) -> Result<Self, Error> {
        Self::with(address, Duration::from_secs(60))
    }

    /// `sending` is how long a message may take to leave. Servers wait no longer than a minute.
    fn with(address: &str, sending: Duration) -> Result<Self, Error> {
        let address = normalize(address)?;
        #[expect(
            deprecated,
            reason = "the vault inside has its own encryption, which such computers do not break"
        )]
        let provider = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .https_only(address.starts_with("https:"))
            .http_status_as_error(false)
            // The token must not go anywhere else.
            .max_redirects(0)
            .user_agent("plainshell")
            .timeout_resolve(Some(Duration::from_secs(20)))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_send_request(Some(sending))
            .timeout_send_body(Some(sending))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build()
            .into();
        Ok(Self { address, agent })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn about(&self) -> Result<About, Error> {
        read(call(self.get_from("about"))?)
    }

    /// What is needed to turn the password into a proof.
    pub fn start(&self, account: &str) -> Result<Vec<u8>, Error> {
        let account = account_name(account).ok_or(Error::Name)?;
        let started: Started = read(send(self.post("start"), &Start { account })?)?;
        Ok(started.start)
    }

    pub fn sign_in(&self, account: &str, proof: &str, device: Uuid) -> Result<SignedIn, Error> {
        let message = SignIn {
            account: account_name(account).ok_or(Error::Name)?,
            proof: proof.into(),
            device,
        };
        read(send(self.post("sign-in"), &message)?)
    }

    /// Gives the token for this computer.
    pub fn create(
        &self,
        account: &str,
        proof: &str,
        device: Uuid,
        invitation: Option<&str>,
        version: Uuid,
        data: &[u8],
    ) -> Result<String, Error> {
        let message = Create {
            account: account_name(account).ok_or(Error::Name)?,
            proof: proof.into(),
            device,
            invitation: invitation.map(Into::into),
            version,
            data: data.into(),
        };
        let created: Created = read(send(self.post("accounts"), &message)?)?;
        Ok(created.token)
    }

    /// The newest version, unless that is `after`.
    pub fn get(&self, token: &str, after: Uuid) -> Result<Option<Vec<u8>>, Error> {
        let request = self.get_from(&format!("vault?after={after}"));
        let answer = call(with_token(request, token))?;
        if answer.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        let stored: Stored = read(answer)?;
        Ok(Some(stored.data))
    }

    /// [`Error::Conflict`] means that `after` is not the newest version.
    pub fn put(&self, token: &str, after: Uuid, version: Uuid, data: &[u8]) -> Result<(), Error> {
        let request = self.agent.put(self.path("vault"));
        let message = Put {
            after,
            version,
            data: data.into(),
        };
        send(with_token(request, token), &message).map(drop)
    }

    /// Also signs out all other computers.
    pub fn change_password(
        &self,
        token: &str,
        proof: &str,
        new_proof: &str,
        after: Uuid,
        version: Uuid,
        data: &[u8],
    ) -> Result<(), Error> {
        let message = Password {
            proof: proof.into(),
            new_proof: new_proof.into(),
            after,
            version,
            data: data.into(),
        };
        send(with_token(self.post("password"), token), &message).map(drop)
    }

    pub fn devices(&self, token: &str) -> Result<Vec<Device>, Error> {
        read(call(with_token(self.get_from("devices"), token))?)
    }

    pub fn sign_out(&self, token: &str, device: Uuid) -> Result<(), Error> {
        let request = self.agent.delete(self.path(&format!("devices/{device}")));
        call(with_token(request, token)).map(drop)
    }

    pub fn delete_account(&self, token: &str, proof: &str) -> Result<(), Error> {
        let message = Delete {
            proof: proof.into(),
        };
        send(with_token(self.post("account/delete"), token), &message).map(drop)
    }

    fn path(&self, path: &str) -> String {
        format!("{}/v1/{path}", self.address)
    }

    fn get_from(&self, path: &str) -> RequestBuilder<WithoutBody> {
        self.agent.get(self.path(path))
    }

    fn post(&self, path: &str) -> RequestBuilder<WithBody> {
        self.agent.post(self.path(path))
    }
}

fn normalize(address: &str) -> Result<String, Error> {
    let address = address.trim();
    let address = match address.contains("://") {
        true => address.into(),
        false => format!("https://{address}"),
    };
    let uri: Uri = address.parse().map_err(|_| Error::Address)?;
    let authority = uri.authority().ok_or(Error::Address)?;
    let host = authority.host().to_ascii_lowercase();
    let is_odd = authority.as_str().contains('@') || authority.as_str().ends_with(':');
    if host.is_empty() || is_odd || uri.query().is_some() {
        return Err(Error::Address);
    }
    let scheme = match uri.scheme_str() {
        Some("https") => "https",
        Some("http") if ["localhost", "127.0.0.1", "[::1]"].contains(&&*host) => "http",
        Some("http") => return Err(Error::Insecure),
        _ => return Err(Error::Address),
    };
    let port = authority.port().map(|port| format!(":{port}"));
    let path = uri.path().trim_end_matches('/');
    Ok(format!(
        "{scheme}://{host}{}{path}",
        port.unwrap_or_default()
    ))
}

fn with_token<Any>(request: RequestBuilder<Any>, token: &str) -> RequestBuilder<Any> {
    request.header("Authorization", format!("Bearer {token}"))
}

fn call(request: RequestBuilder<WithoutBody>) -> Result<Response<Body>, Error> {
    check(request.call())
}

fn send(
    request: RequestBuilder<WithBody>,
    message: &impl Serialize,
) -> Result<Response<Body>, Error> {
    let text = serde_json::to_vec(message).expect("messages are plain data");
    check(request.content_type("application/json").send(&text[..]))
}

fn check(answer: Result<Response<Body>, ureq::Error>) -> Result<Response<Body>, Error> {
    let answer = answer.map_err(problem)?;
    let status = answer.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(answer);
    }
    let refused = read::<Refused>(answer).map(|refused| refused.error);
    Err(match (refused, status) {
        (Ok(Refusal::SignedOut), _) => Error::SignedOut,
        (Ok(Refusal::WrongProof), _) => Error::WrongSignIn,
        (Ok(Refusal::NotInvited), _) => Error::NotInvited,
        (Ok(Refusal::SignUpClosed), _) => Error::SignUpClosed,
        (Ok(Refusal::NameTaken), _) => Error::NameTaken,
        (Ok(Refusal::Name), _) => Error::Name,
        (Ok(Refusal::Conflict), _) => Error::Conflict,
        // A proxy in front of the server can say these too.
        (Ok(Refusal::TooLarge), _) | (_, 413) => Error::TooLarge,
        (Ok(Refusal::TooManyTries), _) | (_, 429) => Error::TooManyTries,
        (_, 300..=399 | 404 | 405) => Error::NotASyncServer,
        _ => Error::Answer(status),
    })
}

fn read<T: DeserializeOwned>(answer: Response<Body>) -> Result<T, Error> {
    let mut body = answer.into_body();
    let text = body.with_config().limit(ANSWER_LIMIT).read_to_vec();
    serde_json::from_slice(&text.map_err(problem)?).map_err(|_| Error::NotASyncServer)
}

fn problem(error: ureq::Error) -> Error {
    match error {
        ureq::Error::Io(error) => Error::Connection(error.to_string()),
        error => Error::Connection(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::{net::TcpListener, sync::mpsc, thread};

    use super::*;

    #[test]
    fn an_upload_that_gets_stuck_ends() {
        // It accepts the connection, but never reads.
        let stuck = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", stuck.local_addr().unwrap());
        let server = Server::with(&address, Duration::from_millis(500)).unwrap();
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            let data = vec![7; 20_000_000];
            tell.send(server.put("token", Uuid::nil(), Uuid::nil(), &data))
        });
        let result = told.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(result, Err(Error::Connection(_))));
    }
}
