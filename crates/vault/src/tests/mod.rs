mod file;
mod model;

use crate::{Auth, Host, HostId, Secret};

pub fn host(name: &str) -> Host {
    Host {
        id: HostId::new(),
        name: name.into(),
        address: format!("{name}.example.com"),
        port: 22,
        username: "admin".into(),
        auth: Auth::Interactive,
        group: None,
        tags: vec![],
    }
}

pub fn secret(text: &str) -> Secret {
    Secret::new(text.into())
}
