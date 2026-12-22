use std::time::Duration;

use super::*;
use crate::certificate::tests::{days, TestAuthority, TestCertificate, Validity};

fn provider() -> Arc<CryptoProvider> {
    #[expect(deprecated, reason = "the client uses the same provider")]
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The verifier of macOS, or of the platform that runs the tests
fn platform() -> Arc<dyn ServerCertVerifier> {
    Arc::new(rustls_platform_verifier::Verifier::new(provider()).unwrap())
}

fn verifier(trusted: Option<Fingerprint>) -> Verifier {
    let issuers = Arc::new(PlatformIssuers::default());
    Verifier::new(platform(), issuers, trusted, Arc::default())
}

/// The same, as on a Mac that trusts `authority`, without asking the Mac's keychain
fn verifier_trusting(authority: &TestAuthority, trusted: Option<Fingerprint>) -> Verifier {
    let roots = vec![authority.der.clone()];
    let platform =
        rustls_platform_verifier::Verifier::new_with_extra_roots(roots.clone(), provider());
    let issuers = Arc::new(PlatformIssuers { anchors: roots });
    Verifier::new(
        Arc::new(platform.unwrap()),
        issuers,
        trusted,
        Arc::default(),
    )
}

/// A platform with one verdict on every certificate
#[derive(Debug)]
struct Platform(rustls::Error);

impl ServerCertVerifier for Platform {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Err(self.0.clone())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        unreachable!()
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        unreachable!()
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        Vec::new()
    }
}

#[derive(Debug)]
struct Issuers(Option<bool>);

impl super::Issuers for Issuers {
    fn trust(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>]) -> Option<bool> {
        self.0
    }
}

/// An error of macOS that rustls-platform-verifier doesn't map, with its code
#[derive(Debug)]
struct AppleError(i64);

impl fmt::Display for AppleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "“localhost” certificate is not trusted: {}", self.0)
    }
}

impl std::error::Error for AppleError {}

fn apple(code: i64) -> rustls::Error {
    let error = OtherError(Arc::new(AppleError(code)));
    rustls::Error::InvalidCertificate(CertificateError::Other(error))
}

fn faked(verdict: rustls::Error, issuers: Option<bool>, trusted: Option<Fingerprint>) -> Verifier {
    let platform = Arc::new(Platform(verdict));
    Verifier::new(
        platform,
        Arc::new(Issuers(issuers)),
        trusted,
        Arc::default(),
    )
}

fn verify(
    verifier: &Verifier,
    certificate: &TestCertificate,
    host: &str,
) -> Result<ServerCertVerified, rustls::Error> {
    let host = ServerName::try_from(host).unwrap();
    verifier.verify_server_cert(&certificate.der, &[], &host, &[], UnixTime::now())
}

/// What the verifier says about a certificate that it refused
fn refused(verdict: Result<ServerCertVerified, rustls::Error>) -> (CertificateRefusal, bool) {
    match verdict {
        Err(rustls::Error::InvalidCertificate(CertificateError::Other(other))) => {
            let refused = other.0.downcast_ref::<Refused>().unwrap();
            (refused.refusal.clone(), refused.changed)
        }
        Ok(_) => panic!("the certificate was accepted"),
        Err(_) => panic!("the refusal carries no certificate"),
    }
}

#[test]
fn a_certificate_that_macos_refuses_comes_with_what_the_user_needs_to_trust_it() {
    let authority = TestAuthority::new();
    let long = authority.issue(&["localhost"], Validity::long());
    let verifier = verifier(None);
    let (refusal, changed) = refused(verify(&verifier, &long, "localhost"));
    // Linux has no limit on the days.
    let too_long = cfg!(target_vendor = "apple");
    assert_eq!(refusal.reason, RefusalReason::UnknownIssuer { too_long });
    assert!(!changed);
    let offer = refusal.offer.unwrap();
    assert_eq!(offer.issued_to, ["localhost"]);
    assert_eq!(offer.issued_by, TestAuthority::NAME);
    assert_eq!(offer.certificate, long.trusted());
}

/// macOS reports the 825 days before an issuer that it doesn't trust, so Kanban asks about the issuer again.
#[cfg(target_vendor = "apple")]
#[test]
fn macos_names_its_reasons() {
    let authority = TestAuthority::new();
    let verifier = verifier_trusting(&authority, None);
    let reason = |certificate: &TestCertificate| {
        refused(verify(&verifier, certificate, "localhost"))
            .0
            .reason
    };
    let too_long = authority.issue(&["localhost"], Validity::long());
    assert_eq!(reason(&too_long), RefusalReason::TooLong);
    let attacker = TestAuthority::new();
    let unknown = attacker.issue(&["localhost"], Validity::short());
    assert_eq!(
        reason(&unknown),
        RefusalReason::UnknownIssuer { too_long: false }
    );
    let both = attacker.issue(&["localhost"], Validity::long());
    assert_eq!(
        reason(&both),
        RefusalReason::UnknownIssuer { too_long: true }
    );
}

#[test]
fn too_long_is_the_reason_only_when_the_mac_trusts_the_issuer() {
    const NOT_TRUSTED: i64 = -67843;
    let certificate = TestAuthority::new().issue(&["localhost"], Validity::long());
    let unknown = rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer);
    let purpose = rustls::Error::InvalidCertificate(CertificateError::InvalidPurpose);
    for (case, (verdict, issuers, reason)) in [
        (apple(TOO_LONG), Some(true), RefusalReason::TooLong),
        (
            apple(TOO_LONG),
            Some(false),
            RefusalReason::UnknownIssuer { too_long: true },
        ),
        (apple(TOO_LONG), None, RefusalReason::Other),
        (
            apple(NOT_TRUSTED),
            Some(false),
            RefusalReason::UnknownIssuer { too_long: false },
        ),
        (apple(NOT_TRUSTED), Some(true), RefusalReason::Other),
        (
            unknown,
            Some(true),
            RefusalReason::UnknownIssuer { too_long: false },
        ),
        (purpose, Some(false), RefusalReason::Other),
    ]
    .into_iter()
    .enumerate()
    {
        let verifier = faked(verdict.clone(), issuers, None);
        let (refusal, _) = refused(verify(&verifier, &certificate, "localhost"));
        assert_eq!(refusal.reason, reason, "case {case}");
        assert_eq!(refusal.offer.unwrap().certificate, certificate.trusted());
    }
}

#[test]
fn a_certificate_for_other_hosts_names_them() {
    let authority = TestAuthority::new();
    let other = authority.issue(&["other.test", "10.0.0.5"], Validity::short());
    let verifier = faked(apple(TOO_LONG), Some(true), Some(other.fingerprint()));
    let (refusal, changed) = refused(verify(&verifier, &other, "jira.acme.test"));
    let reason = RefusalReason::OtherHost {
        issued_for: vec!["other.test".into(), "10.0.0.5".into()],
        host: "jira.acme.test".into(),
    };
    assert_eq!(
        (refusal.reason, refusal.offer, changed),
        (reason, None, false)
    );
}

#[test]
fn the_trusted_certificate_is_accepted_and_no_other() {
    let authority = TestAuthority::new();
    let long = authority.issue(&["localhost", "127.0.0.1"], Validity::long());
    let another = authority.issue(&["localhost", "127.0.0.1"], Validity::long());
    let verifier = verifier(Some(long.fingerprint()));
    assert!(!verifier.used.load(Ordering::Relaxed));
    assert!(verify(&verifier, &long, "localhost").is_ok());
    assert!(verify(&verifier, &long, "127.0.0.1").is_ok());
    assert!(verifier.used.load(Ordering::Relaxed));

    let (refusal, changed) = refused(verify(&verifier, &another, "localhost"));
    assert!(changed);
    assert_eq!(refusal.offer.unwrap().certificate, another.trusted());
}

#[test]
fn what_macos_accepts_needs_no_trusted_certificate() {
    let authority = TestAuthority::new();
    let short = authority.issue(&["localhost"], Validity::short());
    let other = authority.issue(&["localhost"], Validity::long());
    for (case, trusted) in [None, Some(other.fingerprint())].into_iter().enumerate() {
        let verifier = verifier_trusting(&authority, trusted);
        assert!(
            verify(&verifier, &short, "localhost").is_ok(),
            "case {case}"
        );
        assert!(!verifier.used.load(Ordering::Relaxed));
    }
}

#[test]
fn a_trusted_certificate_has_to_name_the_host() {
    let authority = TestAuthority::new();
    let other = authority.issue(&["other.test"], Validity::long());
    let verifier = verifier(Some(other.fingerprint()));
    for host in ["localhost", "127.0.0.1", "x.other.test"] {
        let (refusal, changed) = refused(verify(&verifier, &other, host));
        assert_eq!((refusal.offer, changed), (None, false), "{host}");
    }
    assert!(verify(&verifier, &other, "other.test").is_ok());
}

#[test]
fn a_trusted_certificate_counts_only_within_its_dates() {
    let authority = TestAuthority::new();
    for (validity, reason) in [
        (
            Validity {
                from: days(-800),
                to: days(-400),
            },
            RefusalReason::Expired,
        ),
        (
            Validity {
                from: days(10),
                to: days(300),
            },
            RefusalReason::NotValidYet,
        ),
    ] {
        let certificate = authority.issue(&["localhost"], validity);
        let verifier = verifier(Some(certificate.fingerprint()));
        let (refusal, changed) = refused(verify(&verifier, &certificate, "localhost"));
        assert_eq!(
            (refusal.reason, refusal.offer, changed),
            (reason, None, false)
        );
    }
    let certificate = authority.issue(&["localhost"], Validity::long());
    let verifier = verifier(Some(certificate.fingerprint()));
    let host = ServerName::try_from("localhost").unwrap();
    let at = |secs| UnixTime::since_unix_epoch(Duration::from_secs(secs));
    let after = at(days(5 * 365 + 1));
    let verdict = verifier.verify_server_cert(&certificate.der, &[], &host, &[], after);
    assert_eq!(refused(verdict).0.reason, RefusalReason::Expired);
}

/// The platform's other verdicts stand, such as a certificate that its issuer revoked.
#[test]
fn only_a_refused_certificate_can_be_trusted() {
    let certificate = TestAuthority::new().issue(&["localhost"], Validity::long());
    for error in [
        rustls::Error::InvalidCertificate(CertificateError::Revoked),
        rustls::Error::General("no roots".into()),
    ] {
        let verifier = faked(error.clone(), Some(false), Some(certificate.fingerprint()));
        let verdict = verify(&verifier, &certificate, "localhost");
        assert_eq!(verdict.unwrap_err(), error);
    }
    let unknown = rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer);
    let verifier = faked(unknown, Some(false), Some(certificate.fingerprint()));
    assert!(verify(&verifier, &certificate, "localhost").is_ok());
    let verdict = verify(
        &verifier,
        &TestCertificate {
            der: vec![0x30, 0].into(),
            ..certificate
        },
        "localhost",
    );
    assert_eq!(
        verdict.unwrap_err(),
        rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer)
    );
}
