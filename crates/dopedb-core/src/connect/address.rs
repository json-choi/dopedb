//! Reads a connection string, so a person can paste what their hosting shows them
//! instead of filling in every field.

use percent_encoding::percent_decode_str;
use url::Url;

use crate::model::{Engine, Server, Target, Tls};

/// What a connection string said.
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    pub target: Target,
    pub password: Option<String>,
}

/// `postgres://`, `mysql://` and `sqlite:` addresses, also with `jdbc:` in front.
/// Anything else is not a connection string.
pub fn parse(text: &str) -> Option<Address> {
    let text = text.trim().trim_matches(['"', '\'']);
    let text = text.strip_prefix("jdbc:").unwrap_or(text);
    if let Some(path) = text.strip_prefix("sqlite:") {
        let path = path.strip_prefix("//").unwrap_or(path);
        let path = path.split('?').next().unwrap_or_default();
        return (!path.is_empty() && path != ":memory:").then(|| Address {
            target: Target::Sqlite {
                path: decode(path).into(),
            },
            password: None,
        });
    }
    let url = Url::parse(text).ok()?;
    let engine = match url.scheme() {
        "postgres" | "postgresql" => Engine::Postgres,
        "mysql" | "mariadb" => Engine::Mysql,
        _ => return None,
    };
    let mut server = Server {
        host: decode(url.host_str()?.trim_matches(['[', ']'])),
        port: url.port().or(engine.default_port())?,
        database: decode(url.path().trim_start_matches('/')),
        username: decode(url.username()),
        ..Server::default()
    };
    let mut password = url.password().map(decode);
    for (key, value) in url.query_pairs() {
        match key.to_ascii_lowercase().as_str() {
            "user" | "username" => server.username = value.into_owned(),
            "password" => password = Some(value.into_owned()),
            "sslmode" | "ssl-mode" => server.tls = tls(&value),
            "sslrootcert" | "ssl-ca" => server.ca_file = Some(value.into_owned().into()),
            _ => {}
        }
    }
    let target = match engine {
        Engine::Mysql => Target::Mysql(server),
        _ => Target::Postgres(server),
    };
    Some(Address { target, password })
}

/// The words both PostgreSQL and MySQL use for how strictly to encrypt.
pub fn tls(mode: &str) -> Tls {
    match mode.to_ascii_lowercase().replace('_', "-").as_str() {
        "disable" | "disabled" => Tls::Off,
        "require" | "required" => Tls::Require,
        "verify-ca" | "verify-full" | "verify-identity" => Tls::Verify,
        _ => Tls::Prefer,
    }
}

fn decode(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_address_fills_every_field_it_names() {
        let address =
            parse(" postgresql://app:p%40ss%2Fword@db.example.test:6543/shop?sslmode=verify-full ")
                .expect("an address");
        let server = address.target.server().expect("a server");
        assert_eq!(server.host, "db.example.test");
        assert_eq!(server.port, 6543);
        assert_eq!(server.database, "shop");
        assert_eq!(server.username, "app");
        assert_eq!(server.tls, Tls::Verify);
        assert_eq!(address.password.as_deref(), Some("p@ss/word"));

        let address = parse("jdbc:mysql://[::1]/shop?user=root&password=x").expect("an address");
        assert_eq!(address.target.engine(), Engine::Mysql);
        let server = address.target.server().expect("a server");
        assert_eq!((server.host.as_str(), server.port), ("::1", 3306));
        assert_eq!(server.username, "root");
        assert_eq!(address.password.as_deref(), Some("x"));

        let address = parse("sqlite:///tmp/shop.db?mode=ro").expect("an address");
        assert_eq!(address.target.address(), "/tmp/shop.db");
        assert!(parse("https://example.test/shop").is_none());
        assert!(parse("SELECT 1").is_none());
    }
}
