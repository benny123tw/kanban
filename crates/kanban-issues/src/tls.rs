//! TLS for the requests to one server. macOS decides which certificates to trust, and a connection can trust one more
//! leaf certificate that macOS refuses (docs/DESIGN.md §5.8).

use std::fmt;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use kanban_core::issues::Fingerprint;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, OtherError,
    SignatureScheme, StreamOwned,
};
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport,
    TransportAdapter,
};

use crate::certificate::{Leaf, RefusedCertificate};

/// macOS's `errSecCertificateValidityPeriodTooLong`: more than 825 days, for a certificate issued after June 2019
const TOO_LONG: i64 = -67901;

/// Why macOS refused a certificate, in so far as Kanban can tell
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefusalReason {
    /// It doesn't name the server's host.
    OtherHost {
        /// The names that it does name
        issued_for: Vec<String>,
        host: String,
    },
    Expired,
    NotValidYet,
    /// The Mac doesn't trust its issuer.
    UnknownIssuer {
        /// It is also valid for longer than macOS allows.
        too_long: bool,
    },
    /// The Mac trusts its issuer, but the certificate is valid for longer than macOS allows. Browsers built on Chromium
    /// accept it.
    TooLong,
    Other,
}

/// What came of a certificate that macOS refused
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateRefusal {
    pub reason: RefusalReason,
    /// Set when the user can trust the certificate for this connection: it names the server's host, and today is within
    /// its dates.
    pub offer: Option<RefusedCertificate>,
}

/// The error that the verifier gives rustls, which hands it to ureq unchanged
#[derive(Debug)]
pub(crate) struct Refused {
    pub refusal: CertificateRefusal,
    /// The connection trusts another certificate.
    pub changed: bool,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the server's certificate is not trusted")
    }
}

impl std::error::Error for Refused {}

/// Whether the Mac trusts the issuer of a certificate that it refused
pub(crate) trait Issuers: fmt::Debug + Send + Sync {
    /// None when Kanban can't tell
    fn trust(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
    ) -> Option<bool>;
}

/// The Mac's judgement of the chain, by the rules for any certificate. Those for the certificate of a server add the
/// limit of 825 days, which macOS reports before an issuer that it doesn't trust.
#[derive(Debug, Default)]
pub(crate) struct PlatformIssuers {
    /// Trusted beside those that the Mac trusts, as `rustls_platform_verifier::Verifier::new_with_extra_roots` does
    #[cfg_attr(
        not(target_vendor = "apple"),
        expect(dead_code, reason = "only macOS asks about the issuer")
    )]
    pub anchors: Vec<CertificateDer<'static>>,
}

#[cfg(target_vendor = "apple")]
impl Issuers for PlatformIssuers {
    fn trust(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
    ) -> Option<bool> {
        use security_framework::{certificate::SecCertificate, policy::SecPolicy, trust::SecTrust};

        let read = |der: &CertificateDer<'_>| SecCertificate::from_der(der).ok();
        let chain = std::iter::once(end_entity).chain(intermediates);
        let chain = chain.map(read).collect::<Option<Vec<_>>>()?;
        let anchors = self.anchors.iter().map(read).collect::<Option<Vec<_>>>()?;
        let mut trust =
            SecTrust::create_with_certificates(&chain, &[SecPolicy::create_x509()]).ok()?;
        if !anchors.is_empty() {
            trust.set_anchor_certificates(&anchors).ok()?;
            trust.set_trust_anchor_certificates_only(false).ok()?;
        }
        Some(trust.evaluate_with_error().is_ok())
    }
}

#[cfg(not(target_vendor = "apple"))]
impl Issuers for PlatformIssuers {
    fn trust(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>]) -> Option<bool> {
        None
    }
}

/// Accepts what the platform accepts. Of what macOS refuses, it accepts the leaf certificate whose SHA-256 is the
/// trusted one, while it names the host and today is within its dates. The handshake still proves that the server
/// holds that certificate's key.
#[derive(Debug)]
pub(crate) struct Verifier {
    platform: Arc<dyn ServerCertVerifier>,
    issuers: Arc<dyn Issuers>,
    trusted: Option<Fingerprint>,
    /// Set once the trusted certificate let through a certificate that macOS refused
    used: Arc<AtomicBool>,
}

impl Verifier {
    pub fn new(
        platform: Arc<dyn ServerCertVerifier>,
        issuers: Arc<dyn Issuers>,
        trusted: Option<Fingerprint>,
        used: Arc<AtomicBool>,
    ) -> Self {
        Self {
            platform,
            issuers,
            trusted,
            used,
        }
    }

    fn reason(
        &self,
        refused: &CertificateError,
        leaf: &Leaf,
        chain: (&CertificateDer<'_>, &[CertificateDer<'_>]),
        server_name: &ServerName<'_>,
        now: UnixTime,
    ) -> RefusalReason {
        if !leaf.names(server_name) {
            return RefusalReason::OtherHost {
                issued_for: leaf.refused().issued_to,
                host: server_name.to_str().into_owned(),
            };
        }
        if leaf.is_not_valid_yet(now) {
            return RefusalReason::NotValidYet;
        }
        if !leaf.is_valid_at(now) {
            return RefusalReason::Expired;
        }
        let too_long = match refused {
            CertificateError::UnknownIssuer => {
                return RefusalReason::UnknownIssuer { too_long: false }
            }
            CertificateError::Other(other) => apple_code(other) == Some(TOO_LONG),
            _ => return RefusalReason::Other,
        };
        match (self.issuers.trust(chain.0, chain.1), too_long) {
            (Some(false), too_long) => RefusalReason::UnknownIssuer { too_long },
            (Some(true), true) => RefusalReason::TooLong,
            _ => RefusalReason::Other,
        }
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let platform = self.platform.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        );
        let refused = match platform {
            Err(rustls::Error::InvalidCertificate(refused))
                if !matches!(refused, CertificateError::Revoked) =>
            {
                refused
            }
            verdict => return verdict,
        };
        let Some(leaf) = Leaf::parse(end_entity) else {
            return Err(rustls::Error::InvalidCertificate(refused));
        };
        let can_trust = leaf.names(server_name) && leaf.is_valid_at(now);
        if can_trust && self.trusted == Some(leaf.fingerprint) {
            self.used.store(true, Ordering::Relaxed);
            return Ok(ServerCertVerified::assertion());
        }
        let chain = (end_entity, intermediates);
        let refused = Refused {
            refusal: CertificateRefusal {
                reason: self.reason(&refused, &leaf, chain, server_name, now),
                offer: can_trust.then(|| leaf.refused()),
            },
            changed: can_trust && self.trusted.is_some(),
        };
        let refused = CertificateError::Other(OtherError(Arc::new(refused)));
        Err(rustls::Error::InvalidCertificate(refused))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.platform.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.platform.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.platform.supported_verify_schemes()
    }
}

/// rustls-platform-verifier ends the text of an error of macOS that it does not map with the code, after `: `.
fn apple_code(error: &OtherError) -> Option<i64> {
    let text = error.to_string();
    text.rsplit_once(": ")?.1.parse().ok()
}

/// The rustls configuration of one connection, or why the platform has no verifier. `used` is set once the trusted
/// certificate let a connection through.
pub(crate) fn config(
    provider: Arc<CryptoProvider>,
    trusted: Option<Fingerprint>,
    used: Arc<AtomicBool>,
) -> Result<Arc<ClientConfig>, rustls::Error> {
    // The verifier of the platform also accepts a private certificate authority that the user's Mac trusts.
    let platform = rustls_platform_verifier::Verifier::new(provider.clone())?;
    let issuers = Arc::new(PlatformIssuers::default());
    let verifier = Verifier::new(Arc::new(platform), issuers, trusted, used);
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// Wraps a connection in TLS. ureq's own connector builds its configuration from options that have no place for a
/// verifier.
#[derive(Debug)]
pub(crate) struct TlsConnector(pub Result<Arc<ClientConfig>, rustls::Error>);

impl<In: Transport> Connector<In> for TlsConnector {
    type Out = Either<In, TlsTransport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else {
            return Ok(None);
        };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let config = self.0.clone()?;
        let host = details.uri.host().unwrap_or_default();
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let name = ServerName::try_from(host).map_err(|_| ureq::Error::Tls("not a host name"))?;
        let mut connection = ClientConnection::new(config, name.to_owned())?;
        let mut socket = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        socket.set_timeout(details.timeout);
        connection.complete_io(&mut socket)?;
        Ok(Some(Either::B(TlsTransport {
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
            stream: StreamOwned::new(connection, socket),
        })))
    }
}

pub(crate) struct TlsTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl Transport for TlsTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        self.stream.write_all(&self.buffers.output()[..amount])?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let amount = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

impl fmt::Debug for TlsTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsTransport").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
