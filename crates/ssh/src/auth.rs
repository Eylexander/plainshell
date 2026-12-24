//! Signing in, once the server is known to be the right one.

use std::sync::Arc;

use russh::{
    MethodKind, MethodSet,
    client::{AuthResult, Handle, KeyboardInteractiveAuthResponse as Interactive},
    keys::{HashAlg, PrivateKeyWithHashAlg},
};
use zeroize::Zeroizing;

use crate::{
    Error, Event, Prompt, SignIn,
    connect::{Asker, Client, printable},
    keys,
};

const ATTEMPTS: usize = 3;
const NOT_ACCEPTED: &str = "That was not accepted. Try again.";

enum Outcome {
    Done,
    /// This step worked, but the server wants another one.
    More(MethodSet),
}

pub(crate) struct Auth<'a> {
    pub handle: &'a mut Handle<Client>,
    pub username: &'a str,
    pub asker: &'a Asker,
}

impl Auth<'_> {
    pub async fn sign_in(mut self, how: SignIn) -> Result<(), Error> {
        // The answer to this empty attempt says which methods the server accepts.
        let offered = match self.handle.authenticate_none(self.username).await? {
            AuthResult::Success => return Ok(()),
            AuthResult::Failure {
                remaining_methods, ..
            } => remaining_methods,
        };
        let mut outcome = match how {
            SignIn::Key {
                private,
                passphrase,
            } => {
                need(&offered, &[MethodKind::PublicKey], "key")?;
                self.key(&private, passphrase.as_ref().map(|p| p.as_str()))
                    .await?
            }
            SignIn::Password(saved) => {
                need(
                    &offered,
                    &[MethodKind::Password, MethodKind::KeyboardInteractive],
                    "password",
                )?;
                if offered.contains(&MethodKind::Password) {
                    self.password(saved).await?
                } else {
                    self.interactive(saved).await?
                }
            }
            SignIn::Interactive => {
                need(&offered, &[MethodKind::KeyboardInteractive], "prompt")?;
                self.interactive(None).await?
            }
        };
        while let Outcome::More(wanted) = outcome {
            outcome = if wanted.contains(&MethodKind::KeyboardInteractive) {
                self.interactive(None).await?
            } else if wanted.contains(&MethodKind::Password) {
                self.password(None).await?
            } else {
                need(&wanted, &[MethodKind::Password], "password")?;
                return Err(Error::Rejected("sign-in"));
            };
        }
        Ok(())
    }

    async fn key(&mut self, private: &str, passphrase: Option<&str>) -> Result<Outcome, Error> {
        let key = keys::read(private, passphrase)?;
        // Servers that do not list what they support still know SHA-256.
        let hash = if key.algorithm().is_rsa() {
            let supported = self.handle.best_supported_rsa_hash().await?;
            supported.unwrap_or(Some(HashAlg::Sha256))
        } else {
            None
        };
        let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
        match self
            .handle
            .authenticate_publickey(self.username, key)
            .await?
        {
            AuthResult::Success => Ok(Outcome::Done),
            AuthResult::Failure {
                partial_success: true,
                remaining_methods,
            } => Ok(Outcome::More(remaining_methods)),
            AuthResult::Failure { .. } => Err(Error::Rejected("key")),
        }
    }

    async fn password(&mut self, mut saved: Option<Zeroizing<String>>) -> Result<Outcome, Error> {
        for attempt in 0..ATTEMPTS {
            let password = match saved.take() {
                Some(password) => password,
                None => {
                    let text = if attempt == 0 { "" } else { NOT_ACCEPTED };
                    let prompt = Prompt {
                        text: "Password".into(),
                        echo: false,
                    };
                    let mut answers = self.ask(text.into(), vec![prompt]).await?;
                    answers.pop().ok_or(Error::Cancelled)?
                }
            };
            let result = self
                .handle
                .authenticate_password(self.username, password.as_str())
                .await;
            match result {
                Ok(AuthResult::Success) => return Ok(Outcome::Done),
                Ok(AuthResult::Failure {
                    partial_success: true,
                    remaining_methods,
                }) => return Ok(Outcome::More(remaining_methods)),
                Ok(AuthResult::Failure {
                    remaining_methods, ..
                }) => {
                    if !remaining_methods.contains(&MethodKind::Password) {
                        break;
                    }
                }
                // Some servers hang up instead of refusing the last attempt.
                Err(_) if attempt > 0 => break,
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::Rejected("password"))
    }

    /// A saved password answers the first hidden prompt, because many servers ask for the
    /// password this way.
    async fn interactive(
        &mut self,
        mut saved: Option<Zeroizing<String>>,
    ) -> Result<Outcome, Error> {
        for attempt in 0..ATTEMPTS {
            let mut retry = attempt > 0;
            let mut step = match self
                .handle
                .authenticate_keyboard_interactive_start(self.username, None)
                .await
            {
                Ok(step) => step,
                Err(_) if attempt > 0 => break,
                Err(error) => return Err(error.into()),
            };
            loop {
                match step {
                    Interactive::Success => return Ok(Outcome::Done),
                    Interactive::Failure {
                        partial_success: true,
                        remaining_methods,
                    } => return Ok(Outcome::More(remaining_methods)),
                    Interactive::Failure {
                        remaining_methods, ..
                    } => {
                        if !remaining_methods.contains(&MethodKind::KeyboardInteractive) {
                            return Err(Error::Rejected("answers"));
                        }
                        break;
                    }
                    Interactive::InfoRequest {
                        name,
                        instructions,
                        prompts,
                    } => {
                        let only_hidden = matches!(&prompts[..], [prompt] if !prompt.echo);
                        let answers = if prompts.is_empty() {
                            vec![]
                        } else if let Some(password) = saved.take().filter(|_| only_hidden) {
                            vec![password]
                        } else {
                            let retry = std::mem::take(&mut retry).then_some(NOT_ACCEPTED);
                            let lines: Vec<_> = retry
                                .map(str::to_owned)
                                .into_iter()
                                .chain([name, instructions].map(|t| printable(&t)))
                                .filter(|text| !text.trim().is_empty())
                                .collect();
                            let prompts = prompts
                                .into_iter()
                                .map(|prompt| Prompt {
                                    text: printable(&prompt.prompt)
                                        .trim()
                                        .trim_end_matches(':')
                                        .to_owned(),
                                    echo: prompt.echo,
                                })
                                .collect();
                            self.ask(lines.join("\n"), prompts).await?
                        };
                        let answers = answers.iter().map(|a| a.to_string()).collect();
                        step = self
                            .handle
                            .authenticate_keyboard_interactive_respond(answers)
                            .await?;
                    }
                }
            }
        }
        Err(Error::Rejected("answers"))
    }

    async fn ask(
        &self,
        text: String,
        prompts: Vec<Prompt>,
    ) -> Result<Vec<Zeroizing<String>>, Error> {
        let count = prompts.len();
        let answers = self
            .asker
            .ask(|answer| Event::Ask {
                text,
                prompts,
                answer,
            })
            .await?;
        // The protocol needs exactly one answer for each prompt.
        if answers.len() == count {
            Ok(answers)
        } else {
            Err(Error::Cancelled)
        }
    }
}

fn need(offered: &MethodSet, any: &[MethodKind], wanted: &'static str) -> Result<(), Error> {
    if any.iter().any(|method| offered.contains(method)) {
        return Ok(());
    }
    let names: Vec<_> = offered
        .iter()
        .filter_map(|method| match method {
            MethodKind::Password => Some("password"),
            MethodKind::PublicKey => Some("private key"),
            MethodKind::KeyboardInteractive => Some("server prompts"),
            MethodKind::HostBased => Some("host-based sign-in"),
            MethodKind::GssapiWithMic => Some("Kerberos"),
            _ => None,
        })
        .collect();
    let offered = if names.is_empty() {
        "nothing this app supports".into()
    } else {
        names.join(", ")
    };
    Err(Error::MethodRefused { wanted, offered })
}
