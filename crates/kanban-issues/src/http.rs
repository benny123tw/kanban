use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kanban_core::issues::{Fingerprint, ServerAddress};
use kanban_core::{now_ms, IssueProblem};
use serde::de::DeserializeOwned;
use ureq::http::header::{
    HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, LOCATION, RETRY_AFTER,
};
use ureq::http::StatusCode;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    ConnectProxyConnector, Connector, SocksConnector, TcpConnector,
};
use ureq::{Agent, Error, Proxy};

use crate::tls::{self, CertificateRefusal, Refused, TlsConnector};

const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024;
/// A refusal says in its text whether it is GitHub's secondary rate limit.
const MAX_REFUSAL_BYTES: u64 = 64 * 1024;
const MAX_REDIRECTS: usize = 3;
const TOTAL_COUNT: &str = "x-total-count";
const RATE_LIMIT_REMAINING: &str = "x-ratelimit-remaining";
const RATE_LIMIT_RESET: &str = "x-ratelimit-reset";
/// GitHub asks for at least this long when it says nothing else about a secondary rate limit.
const RATE_LIMIT_WAIT_MS: u64 = 60 * 1000;
/// GitHub's limits reset each hour.
pub(crate) const LONGEST_WAIT_MS: u64 = 60 * 60 * 1000;

#[derive(Debug)]
pub(crate) struct Failure {
    pub problem: IssueProblem,
    pub refusal: Option<Box<CertificateRefusal>>,
    /// The server limits how often a token may ask, and asked Kanban to wait until then.
    pub retry_at_ms: Option<u64>,
}

impl From<IssueProblem> for Failure {
    fn from(problem: IssueProblem) -> Self {
        Self {
            problem,
            refusal: None,
            retry_at_ms: None,
        }
    }
}

/// How many items and pages an answer belongs to, which Gitea gives as `X-Total-Count` and GitHub in its `Link` header
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Pages {
    pub total: Option<u64>,
    pub last: Option<u64>,
}

pub(crate) struct Client {
    agent: Agent,
    address: ServerAddress,
    authorization: HeaderValue,
    headers: Vec<(HeaderName, HeaderValue)>,
    timeout: Duration,
    used_trusted_certificate: Arc<AtomicBool>,
}

impl Client {
    pub fn new(
        address: ServerAddress,
        mut authorization: HeaderValue,
        headers: Vec<(HeaderName, HeaderValue)>,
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
            headers,
            timeout,
            used_trusted_certificate: used,
        }
    }

    pub fn used_trusted_certificate(&self) -> bool {
        self.used_trusted_certificate.load(Ordering::Relaxed)
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        self.get_paged(path).map(|(answer, _)| answer)
    }

    /// With the number of items in all pages, which Gitea gives as `X-Total-Count`
    pub fn get_counted<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<(T, Option<u64>), Failure> {
        self.get_paged(path)
            .map(|(answer, pages)| (answer, pages.total))
    }

    pub fn get_paged<T: DeserializeOwned>(&self, path: &str) -> Result<(T, Pages), Failure> {
        let deadline = Instant::now() + self.timeout;
        let mut url = format!("{}{path}", self.address);
        for _ in 0..=MAX_REDIRECTS {
            let mut request = self
                .agent
                .get(&url)
                .header(AUTHORIZATION, &self.authorization);
            for (name, value) in &self.headers {
                request = request.header(name, value);
            }
            let mut response = request
                .config()
                .timeout_global(Some(deadline.saturating_duration_since(Instant::now())))
                .build()
                .call()
                .map_err(|error| failure(&error))?;
            match response.status() {
                StatusCode::OK => {
                    let pages = pages(response.headers());
                    let body = response.body_mut().with_config().limit(MAX_BODY_BYTES);
                    let body = body.read_to_vec().map_err(|error| failure(&error))?;
                    let answer = serde_json::from_slice(&body);
                    return answer
                        .map(|answer| (answer, pages))
                        .map_err(|_| IssueProblem::UnexpectedAnswer.into());
                }
                StatusCode::UNAUTHORIZED => return Err(IssueProblem::TokenRefused.into()),
                StatusCode::FORBIDDEN => {
                    let retry_at_ms = retry_at_ms(response.headers()).or_else(|| {
                        let body = response.body_mut().with_config().limit(MAX_REFUSAL_BYTES);
                        let text = body.read_to_string().unwrap_or_default();
                        let limited = text.to_ascii_lowercase().contains("rate limit");
                        limited.then(|| now_ms() + RATE_LIMIT_WAIT_MS)
                    });
                    return Err(match retry_at_ms {
                        Some(_) => busy(retry_at_ms),
                        None => IssueProblem::NoPermission.into(),
                    });
                }
                StatusCode::NOT_FOUND => return Err(IssueProblem::NotFound.into()),
                status if status.is_redirection() => {
                    let location = response.headers().get(LOCATION);
                    url = location
                        .and_then(|location| self.address.same_origin(location.to_str().ok()?))
                        .ok_or(IssueProblem::UnexpectedAnswer)?;
                }
                StatusCode::TOO_MANY_REQUESTS => {
                    let retry_at_ms = retry_at_ms(response.headers());
                    return Err(busy(
                        retry_at_ms.or_else(|| Some(now_ms() + RATE_LIMIT_WAIT_MS)),
                    ));
                }
                status if status.is_server_error() => return Err(IssueProblem::Unavailable.into()),
                _ => return Err(IssueProblem::UnexpectedAnswer.into()),
            }
        }
        Err(IssueProblem::UnexpectedAnswer.into())
    }
}

fn busy(retry_at_ms: Option<u64>) -> Failure {
    Failure {
        retry_at_ms,
        ..IssueProblem::Unavailable.into()
    }
}

/// GitHub's `Retry-After` in seconds, or the end of the hour of a token that has no request left. Never more than
/// [`LONGEST_WAIT_MS`] away, so that a wrong header or clock can't stop the rounds for long.
fn retry_at_ms(headers: &HeaderMap) -> Option<u64> {
    let number = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<u64>().ok();
    let now = now_ms();
    let retry_at = if let Some(seconds) = number(RETRY_AFTER.as_str()) {
        now.saturating_add(seconds.saturating_mul(1000))
    } else if number(RATE_LIMIT_REMAINING) == Some(0) {
        let reset_ms = number(RATE_LIMIT_RESET).map(|seconds| seconds.saturating_mul(1000));
        reset_ms.unwrap_or(now + RATE_LIMIT_WAIT_MS)
    } else {
        return None;
    };
    Some(retry_at.min(now + LONGEST_WAIT_MS))
}

fn pages(headers: &HeaderMap) -> Pages {
    let number = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse().ok();
    let link = headers.get("link").and_then(|link| link.to_str().ok());
    Pages {
        total: number(TOTAL_COUNT),
        last: link.and_then(last_page),
    }
}

/// `<https://api.github.com/…?per_page=100&page=3>; rel="last"`
fn last_page(link: &str) -> Option<u64> {
    let last = link.split(',').find(|part| part.contains("rel=\"last\""))?;
    let url = last.split('>').next()?;
    let query = url.split_once('?')?.1;
    let page = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("page="))?;
    page.parse().ok()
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
                    retry_at_ms: None,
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
