//! TLS for the requests to one server. macOS decides which certificates to trust, and a connection can trust one more
//! leaf certificate that macOS refuses (docs/DESIGN.md §5.8).

use std::fmt;
use std::io::{Read, Write};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalReason {
    /// It is valid for longer than macOS allows. Browsers built on Chromium accept it.
    TooLong,
    Expired,
    NotValidYet,
    UnknownIssuer,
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

/// Accepts what the platform accepts. Of what macOS refuses, it accepts the leaf certificate whose SHA-256 is the
/// trusted one, while it names the host and today is within its dates. The handshake still proves that the server
/// holds that certificate's key.
#[derive(Debug)]
pub(crate) struct Verifier {
    platform: Arc<dyn ServerCertVerifier>,
    trusted: Option<Fingerprint>,
}

impl Verifier {
    pub fn new(platform: Arc<dyn ServerCertVerifier>, trusted: Option<Fingerprint>) -> Self {
        Self { platform, trusted }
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
            return Ok(ServerCertVerified::assertion());
        }
        let reason = match refused {
            _ if leaf.is_not_valid_yet(now) => RefusalReason::NotValidYet,
            _ if !leaf.is_valid_at(now) => RefusalReason::Expired,
            CertificateError::UnknownIssuer => RefusalReason::UnknownIssuer,
            CertificateError::Other(other) if apple_code(&other) == Some(TOO_LONG) => {
                RefusalReason::TooLong
            }
            _ => RefusalReason::Other,
        };
        let refused = Refused {
            refusal: CertificateRefusal {
                reason,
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

/// The rustls configuration of one connection, or why the platform has no verifier
pub(crate) fn config(
    provider: Arc<CryptoProvider>,
    trusted: Option<Fingerprint>,
) -> Result<Arc<ClientConfig>, rustls::Error> {
    // The verifier of the platform also accepts a private certificate authority that the user's Mac trusts.
    let platform = rustls_platform_verifier::Verifier::new(provider.clone())?;
    let verifier = Verifier::new(Arc::new(platform), trusted);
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
