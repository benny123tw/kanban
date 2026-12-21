use std::sync::Arc;
use std::time::{Duration, Instant};

use kanban_core::issues::ServerAddress;
use kanban_core::IssueProblem;
use serde::de::DeserializeOwned;
use ureq::http::header::{HeaderValue, AUTHORIZATION, LOCATION};
use ureq::http::StatusCode;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Error, Proxy};

const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 3;

/// Sends GET requests to one server, with its token.
pub(crate) struct Client {
    agent: Agent,
    address: ServerAddress,
    authorization: HeaderValue,
    /// For one read, with its redirects
    timeout: Duration,
}

impl Client {
    pub fn new(
        address: ServerAddress,
        mut authorization: HeaderValue,
        proxy: Option<Proxy>,
        timeout: Duration,
    ) -> Self {
        authorization.set_sensitive(true);
        #[expect(
            deprecated,
            reason = "rustls prefers aws-lc-rs for its post-quantum algorithms, which would add another 0.5 MB to `kan`"
        )]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        // The verifier of the platform also accepts a private certificate authority that the user's Mac trusts.
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .proxy(proxy)
            .user_agent(concat!("kanban/", env!("CARGO_PKG_VERSION")))
            .accept("application/json")
            .http_status_as_error(false)
            // ureq would send the header along to another port of the same host, which is another origin.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .new_agent();
        Self {
            agent,
            address,
            authorization,
            timeout,
        }
    }

    pub fn address(&self) -> &ServerAddress {
        &self.address
    }

    /// `path` is under the server's address, and starts with a slash.
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, IssueProblem> {
        let deadline = Instant::now() + self.timeout;
        let mut url = format!("{}{path}", self.address);
        for _ in 0..=MAX_REDIRECTS {
            let mut response = self
                .agent
                .get(&url)
                .header(AUTHORIZATION, &self.authorization)
                .config()
                .timeout_global(Some(deadline.saturating_duration_since(Instant::now())))
                .build()
                .call()
                .map_err(|error| problem(&error))?;
            match response.status() {
                StatusCode::OK => {
                    let body = response.body_mut().with_config().limit(MAX_BODY_BYTES);
                    let body = body.read_to_vec().map_err(|error| problem(&error))?;
                    return serde_json::from_slice(&body)
                        .map_err(|_| IssueProblem::UnexpectedAnswer);
                }
                StatusCode::UNAUTHORIZED => return Err(IssueProblem::TokenRefused),
                StatusCode::FORBIDDEN => return Err(IssueProblem::NoPermission),
                StatusCode::NOT_FOUND => return Err(IssueProblem::NotFound),
                status if status.is_redirection() => {
                    let location = response.headers().get(LOCATION);
                    url = location
                        .and_then(|location| self.address.same_origin(location.to_str().ok()?))
                        .ok_or(IssueProblem::UnexpectedAnswer)?;
                }
                StatusCode::TOO_MANY_REQUESTS => return Err(IssueProblem::Unavailable),
                status if status.is_server_error() => return Err(IssueProblem::Unavailable),
                _ => return Err(IssueProblem::UnexpectedAnswer),
            }
        }
        Err(IssueProblem::UnexpectedAnswer)
    }
}

fn problem(error: &Error) -> IssueProblem {
    let tls = match error {
        Error::Rustls(error) => Some(error),
        Error::Io(error) => error.get_ref().and_then(|error| error.downcast_ref()),
        _ => None,
    };
    match (tls, error) {
        (Some(rustls::Error::InvalidCertificate(_)), _) => IssueProblem::UntrustedCertificate,
        (Some(_), _)
        | (_, Error::Protocol(_) | Error::Http(_))
        | (_, Error::BodyExceedsLimit(_) | Error::LargeResponseHeader(..)) => {
            IssueProblem::UnexpectedAnswer
        }
        _ => IssueProblem::NoAnswer,
    }
}
