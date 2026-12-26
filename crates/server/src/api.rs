//! What can be asked over HTTP. See [`plainshell_sync::protocol`] for the messages.

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, FromRequest, FromRequestParts, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use http_body_util::BodyExt;
use plainshell_sync::protocol::{
    About, Create, Created, Delete, Have, Password, Put, Refusal, Refused, SignIn, SignUp,
    SignedIn, Start, Started, Stored, account_name,
};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{
    Config, Store,
    limits::Limits,
    store::{Admission, Caller, Failure, Version},
};

/// How long a request may take to arrive.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long a message without a vault can be.
const SMALL: usize = 4096;

struct Shared {
    config: Config,
    store: Arc<Store>,
    limits: Limits,
}

type Server = Arc<Shared>;

pub fn routes(config: Config, store: Arc<Store>) -> Router {
    let limits = Limits::new(config.clock.clone());
    let shared = Shared {
        config,
        store,
        limits,
    };
    Router::new()
        .route("/v1/about", get(about))
        .route("/v1/start", post(start))
        .route("/v1/sign-in", post(sign_in))
        .route("/v1/accounts", post(create))
        .route("/v1/vault", get(fetch).put(put))
        .route("/v1/password", post(change_password))
        .route("/v1/devices", get(devices))
        .route("/v1/devices/{id}", delete(sign_out))
        .route("/v1/account/delete", post(delete_account))
        .with_state(Arc::new(shared))
}

pub enum Problem {
    Refused(Refusal),
    /// The request makes no sense.
    Bad(&'static str),
    Late,
    /// The server has a problem, which only its owner should read about.
    Broken(String),
}

impl From<Refusal> for Problem {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Refused(refusal) => Self::Refused(refusal),
            Failure::Broken(error) => Self::Broken(error.to_string()),
        }
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let error = match self {
            Self::Refused(refusal) => refusal,
            Self::Bad(text) => return (StatusCode::BAD_REQUEST, text).into_response(),
            Self::Late => return StatusCode::REQUEST_TIMEOUT.into_response(),
            Self::Broken(text) => {
                eprintln!("{text}");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        };
        let status = match error {
            Refusal::SignedOut | Refusal::WrongProof => StatusCode::UNAUTHORIZED,
            Refusal::NotInvited | Refusal::SignUpClosed => StatusCode::FORBIDDEN,
            Refusal::NameTaken | Refusal::Conflict => StatusCode::CONFLICT,
            Refusal::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Refusal::Name | Refusal::BadData => StatusCode::UNPROCESSABLE_ENTITY,
            Refusal::TooManyTries => StatusCode::TOO_MANY_REQUESTS,
        };
        (status, Json(Refused { error })).into_response()
    }
}

/// A message, coming or going.
struct Json<T>(T);

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        let text = serde_json::to_vec(&self.0).expect("messages are plain data");
        let kind = (
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        ([kind], text).into_response()
    }
}

impl<T: DeserializeOwned> FromRequest<Server> for Json<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, _: &Server) -> Result<Self, Problem> {
        parse(request, SMALL).await.map(Self)
    }
}

/// A message with a vault in it.
struct WithVault<T>(T);

impl<T: DeserializeOwned> FromRequest<Server> for WithVault<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, server: &Server) -> Result<Self, Problem> {
        // Base64 adds a third.
        let limit = server.config.vault_limit.div_ceil(3) * 4 + SMALL;
        parse(request, limit).await.map(Self)
    }
}

async fn parse<T: DeserializeOwned>(request: Request, limit: usize) -> Result<T, Problem> {
    let reading = read(request.into_body(), limit);
    let text = tokio::time::timeout(PATIENCE, reading)
        .await
        .map_err(|_| Problem::Late)??;
    serde_json::from_slice(&text).map_err(|_| Problem::Bad("This message makes no sense."))
}

/// Reads a message. Of one that is too long, a good part is read and thrown away, because most
/// clients only look at the answer once they have sent everything.
async fn read(mut body: Body, limit: usize) -> Result<Vec<u8>, Problem> {
    let mut text = vec![];
    let mut length = 0;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| Problem::Bad("The message ended too early."))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        length += data.len();
        if length <= limit {
            text.extend_from_slice(&data);
        } else if length <= limit * 8 {
            text = vec![];
        } else {
            break;
        }
    }
    if length > limit {
        return Err(Refusal::TooLarge.into());
    }
    Ok(text)
}

/// The computer that a request comes from. Checked before the message is read.
impl FromRequestParts<Server> for Caller {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, server: &Server) -> Result<Self, Problem> {
        let header = parts.headers.get(header::AUTHORIZATION);
        let token = header
            .and_then(|header| header.to_str().ok()?.strip_prefix("Bearer "))
            .ok_or(Refusal::SignedOut)?
            .to_string();
        in_store(server, move |store| store.caller(&token)).await
    }
}

/// Where a request comes from.
struct Visitor(IpAddr);

impl FromRequestParts<Server> for Visitor {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, server: &Server) -> Result<Self, Problem> {
        let ConnectInfo(from) = ConnectInfo::<SocketAddr>::from_request_parts(parts, server)
            .await
            .map_err(|error| Problem::Broken(error.to_string()))?;
        let proxied = server.config.trust_proxy.then(|| forwarded(&parts.headers));
        Ok(Self(proxied.flatten().unwrap_or(from.ip())))
    }
}

/// The address that the proxy added. Those before it are only what the visitor claims.
fn forwarded(headers: &HeaderMap) -> Option<IpAddr> {
    let last = headers.get_all("x-forwarded-for").iter().next_back()?;
    last.to_str().ok()?.rsplit(',').next()?.trim().parse().ok()
}

/// Does something that needs the password, unless this visitor guessed too often.
async fn with_proof<T: Send + 'static>(
    server: &Server,
    visitor: Visitor,
    account: String,
    work: impl FnOnce(&Store) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Problem> {
    let attempt = server
        .limits
        .guess(visitor.0, account)
        .ok_or(Refusal::TooManyTries)?;
    let result = in_store(server, work).await;
    if !matches!(result, Err(Problem::Refused(Refusal::WrongProof))) {
        server.limits.undo(attempt);
    }
    result
}

/// Runs away from the threads that answer, because the database blocks.
async fn in_store<T: Send + 'static>(
    server: &Server,
    work: impl FnOnce(&Store) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Problem> {
    let server = server.clone();
    match tokio::task::spawn_blocking(move || work(&server.store)).await {
        Ok(result) => Ok(result?),
        Err(error) => Err(Problem::Broken(error.to_string())),
    }
}

fn name(text: &str) -> Result<String, Problem> {
    Ok(account_name(text).ok_or(Refusal::Name)?)
}

fn check_size(server: &Server, data: &[u8]) -> Result<(), Problem> {
    if data.len() > server.config.vault_limit {
        return Err(Refusal::TooLarge.into());
    }
    Ok(())
}

async fn about(State(server): State<Server>) -> Json<About> {
    Json(About {
        version: env!("CARGO_PKG_VERSION").into(),
        sign_up: server.config.sign_up,
    })
}

async fn start(
    State(server): State<Server>,
    Json(message): Json<Start>,
) -> Result<Json<Started>, Problem> {
    let account = name(&message.account)?;
    let start = in_store(&server, move |store| store.start(&account)).await?;
    Ok(Json(Started { start }))
}

async fn sign_in(
    State(server): State<Server>,
    visitor: Visitor,
    Json(message): Json<SignIn>,
) -> Result<Json<SignedIn>, Problem> {
    let account = name(&message.account)?;
    let (token, data) = with_proof(&server, visitor, account.clone(), move |store| {
        store.sign_in(&account, &message.proof, message.device)
    })
    .await?;
    Ok(Json(SignedIn { token, data }))
}

async fn create(
    State(server): State<Server>,
    visitor: Visitor,
    WithVault(message): WithVault<Create>,
) -> Result<(StatusCode, Json<Created>), Problem> {
    let (sign_up, most) = (server.config.sign_up, server.config.max_accounts);
    if sign_up == SignUp::Closed {
        return Err(Refusal::SignUpClosed.into());
    }
    let account = name(&message.account)?;
    check_size(&server, &message.data)?;
    let attempt = server.limits.join(visitor.0).ok_or(Refusal::TooManyTries)?;
    let result = in_store(&server, move |store| {
        let first = Version {
            id: message.version,
            data: &message.data,
        };
        let admission = match sign_up {
            SignUp::Open => Admission::Open,
            _ => Admission::Invitation(message.invitation.as_deref().unwrap_or_default()),
        };
        let (proof, device) = (&message.proof, message.device);
        store.create(admission, most, &account, proof, device, first)
    })
    .await;
    if result.is_err() {
        server.limits.undo(attempt);
    }
    let token = result?;
    Ok((StatusCode::CREATED, Json(Created { token })))
}

async fn fetch(
    State(server): State<Server>,
    caller: Caller,
    Query(have): Query<Have>,
) -> Result<Response, Problem> {
    let data = in_store(&server, move |store| store.get(&caller, have.after)).await?;
    Ok(match data {
        Some(data) => Json(Stored { data }).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

async fn put(
    State(server): State<Server>,
    caller: Caller,
    WithVault(message): WithVault<Put>,
) -> Result<StatusCode, Problem> {
    check_size(&server, &message.data)?;
    in_store(&server, move |store| {
        let new = Version {
            id: message.version,
            data: &message.data,
        };
        store.put(&caller, message.after, new)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn change_password(
    State(server): State<Server>,
    visitor: Visitor,
    caller: Caller,
    WithVault(message): WithVault<Password>,
) -> Result<StatusCode, Problem> {
    check_size(&server, &message.data)?;
    with_proof(&server, visitor, caller.account.clone(), move |store| {
        let new = Version {
            id: message.version,
            data: &message.data,
        };
        let proofs = [&*message.proof, &*message.new_proof];
        store.change_password(&caller, proofs, message.after, new)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn devices(State(server): State<Server>, caller: Caller) -> Result<Response, Problem> {
    let devices = in_store(&server, move |store| store.devices(&caller)).await?;
    Ok(Json(devices).into_response())
}

async fn sign_out(
    State(server): State<Server>,
    caller: Caller,
    Path(device): Path<Uuid>,
) -> Result<StatusCode, Problem> {
    in_store(&server, move |store| store.sign_out(&caller, device)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_account(
    State(server): State<Server>,
    visitor: Visitor,
    caller: Caller,
    Json(message): Json<Delete>,
) -> Result<StatusCode, Problem> {
    with_proof(&server, visitor, caller.account.clone(), move |store| {
        store.delete_account(&caller, &message.proof)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
