use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kanban_core::issues::{Fingerprint, ServerAddress};
use kanban_core::IssueProblem;
use serde::de::DeserializeOwned;
use ureq::http::header::{HeaderValue, AUTHORIZATION, LOCATION};
use ureq::http::StatusCode;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    ConnectProxyConnector, Connector, SocksConnector, TcpConnector,
};
use ureq::{Agent, Error, Proxy};

use crate::tls::{self, CertificateRefusal, Refused, TlsConnector};

const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 3;
const TOTAL_COUNT: &str = "x-total-count";

#[derive(Debug)]
pub(crate) struct Failure {
    pub problem: IssueProblem,
    pub refusal: Option<Box<CertificateRefusal>>,
}

impl From<IssueProblem> for Failure {
    fn from(problem: IssueProblem) -> Self {
        Self {
            problem,
            refusal: None,
        }
    }
}

pub(crate) struct Client {
    agent: Agent,
    address: ServerAddress,
    authorization: HeaderValue,
    timeout: Duration,
    used_trusted_certificate: Arc<AtomicBool>,
}

impl Client {
    pub fn new(
        address: ServerAddress,
        mut authorization: HeaderValue,
        trusted: Option<Fingerprint>,
        proxy: Option<Proxy>,
        timeout: Duration,
    ) -> Self {
        authorization.set_sensitive(true);
        let used = Arc::new(AtomicBool::new(false));
        #[expect(
            deprecated,
            reason = "rustls prefers aws-lc-rs for its post-quantum algorithms, which would add another 0.5 MB to `kan`"
        )]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let connector = ()
            .chain(SocksConnector::default())
            .chain(ConnectProxyConnector::default())
            .chain(TcpConnector::default())
            .chain(TlsConnector(tls::config(provider, trusted, used.clone())));
        let config = Agent::config_builder()
            .proxy(proxy)
            .user_agent(concat!("kanban/", env!("CARGO_PKG_VERSION")))
            .accept("application/json")
            .http_status_as_error(false)
            // ureq would send the header along to another port of the same host, which is another origin.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build();
        let agent = Agent::with_parts(config, connector, DefaultResolver::default());
        Self {
            agent,
            address,
            authorization,
            timeout,
            used_trusted_certificate: used,
        }
    }

    pub fn used_trusted_certificate(&self) -> bool {
        self.used_trusted_certificate.load(Ordering::Relaxed)
    }

    pub fn address(&self) -> &ServerAddress {
        &self.address
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        self.get_counted(path).map(|(answer, _)| answer)
    }

    /// With the number of items in all pages, which Gitea gives as `X-Total-Count`
    pub fn get_counted<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<(T, Option<u64>), Failure> {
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
                .map_err(|error| failure(&error))?;
            match response.status() {
                StatusCode::OK => {
                    let count = response.headers().get(TOTAL_COUNT);
                    let count = count.and_then(|count| count.to_str().ok()?.trim().parse().ok());
                    let body = response.body_mut().with_config().limit(MAX_BODY_BYTES);
                    let body = body.read_to_vec().map_err(|error| failure(&error))?;
                    let answer = serde_json::from_slice(&body);
                    return answer
                        .map(|answer| (answer, count))
                        .map_err(|_| IssueProblem::UnexpectedAnswer.into());
                }
                StatusCode::UNAUTHORIZED => return Err(IssueProblem::TokenRefused.into()),
                StatusCode::FORBIDDEN => return Err(IssueProblem::NoPermission.into()),
                StatusCode::NOT_FOUND => return Err(IssueProblem::NotFound.into()),
                status if status.is_redirection() => {
                    let location = response.headers().get(LOCATION);
                    url = location
                        .and_then(|location| self.address.same_origin(location.to_str().ok()?))
                        .ok_or(IssueProblem::UnexpectedAnswer)?;
                }
                StatusCode::TOO_MANY_REQUESTS => return Err(IssueProblem::Unavailable.into()),
                status if status.is_server_error() => return Err(IssueProblem::Unavailable.into()),
                _ => return Err(IssueProblem::UnexpectedAnswer.into()),
            }
        }
        Err(IssueProblem::UnexpectedAnswer.into())
    }
}

fn failure(error: &Error) -> Failure {
    let tls = match error {
        Error::Rustls(error) => Some(error),
        Error::Io(error) => error.get_ref().and_then(|error| error.downcast_ref()),
        _ => None,
    };
    let problem = match (tls, error) {
        (Some(rustls::Error::InvalidCertificate(refused)), _) => {
            let refused = match refused {
                rustls::CertificateError::Other(other) => other.0.downcast_ref::<Refused>(),
                _ => None,
            };
            return match refused {
                Some(Refused { refusal, changed }) => Failure {
                    problem: if *changed {
                        IssueProblem::CertificateChanged
                    } else {
                        IssueProblem::UntrustedCertificate
                    },
                    refusal: Some(Box::new(refusal.clone())),
                },
                None => IssueProblem::UntrustedCertificate.into(),
            };
        }
        (Some(_), _)
        | (_, Error::Protocol(_) | Error::Http(_))
        | (_, Error::BodyExceedsLimit(_) | Error::LargeResponseHeader(..)) => {
            IssueProblem::UnexpectedAnswer
        }
        _ => IssueProblem::NoAnswer,
    };
    problem.into()
}
