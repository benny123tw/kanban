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

/// The same, as on a Mac that trusts `authority`, without asking the Mac's keychain
fn platform_trusting(authority: &TestAuthority) -> Arc<dyn ServerCertVerifier> {
    let roots = [authority.der.clone()];
    let platform = rustls_platform_verifier::Verifier::new_with_extra_roots(roots, provider());
    Arc::new(platform.unwrap())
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
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_certificate_that_macos_refuses_comes_with_what_the_user_needs_to_trust_it() {
    let authority = TestAuthority::new();
    let long = authority.issue(&["localhost"], Validity::long());
    let verifier = Verifier::new(platform(), None);
    let (refusal, changed) = refused(verify(&verifier, &long, "localhost"));
    // Without the authority, Linux refuses the certificate for its issuer before its dates.
    let reason = if cfg!(target_vendor = "apple") {
        RefusalReason::TooLong
    } else {
        RefusalReason::UnknownIssuer
    };
    assert_eq!(refusal.reason, reason);
    assert!(!changed);
    let offer = refusal.offer.unwrap();
    assert_eq!(offer.issued_to, ["localhost"]);
    assert_eq!(offer.issued_by, TestAuthority::NAME);
    assert_eq!(offer.certificate, long.trusted());
}

#[cfg(target_vendor = "apple")]
#[test]
fn macos_names_its_reason() {
    let authority = TestAuthority::new();
    let verifier = Verifier::new(platform_trusting(&authority), None);
    let too_long = authority.issue(&["localhost"], Validity::long());
    assert_eq!(
        refused(verify(&verifier, &too_long, "localhost")).0.reason,
        RefusalReason::TooLong
    );
    let unknown = TestAuthority::new().issue(&["localhost"], Validity::short());
    let reason = refused(verify(&verifier, &unknown, "localhost")).0.reason;
    assert_eq!(reason, RefusalReason::UnknownIssuer);
}

#[test]
fn the_trusted_certificate_is_accepted_and_no_other() {
    let authority = TestAuthority::new();
    let long = authority.issue(&["localhost", "127.0.0.1"], Validity::long());
    let another = authority.issue(&["localhost", "127.0.0.1"], Validity::long());
    let verifier = Verifier::new(platform(), Some(long.fingerprint()));
    assert!(verify(&verifier, &long, "localhost").is_ok());
    assert!(verify(&verifier, &long, "127.0.0.1").is_ok());

    let (refusal, changed) = refused(verify(&verifier, &another, "localhost"));
    assert!(changed);
    assert_eq!(refusal.offer.unwrap().certificate, another.trusted());
}

#[test]
fn what_macos_accepts_needs_no_trusted_certificate() {
    let authority = TestAuthority::new();
    let short = authority.issue(&["localhost"], Validity::short());
    let other = authority.issue(&["localhost"], Validity::long());
    for trusted in [None, Some(other.fingerprint())] {
        let verifier = Verifier::new(platform_trusting(&authority), trusted);
        assert!(
            verify(&verifier, &short, "localhost").is_ok(),
            "{trusted:?}"
        );
    }
}

#[test]
fn a_trusted_certificate_has_to_name_the_host() {
    let authority = TestAuthority::new();
    let other = authority.issue(&["other.test"], Validity::long());
    let verifier = Verifier::new(platform(), Some(other.fingerprint()));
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
        let verifier = Verifier::new(platform(), Some(certificate.fingerprint()));
        let (refusal, changed) = refused(verify(&verifier, &certificate, "localhost"));
        assert_eq!(
            (refusal.reason, refusal.offer, changed),
            (reason, None, false)
        );
    }
    let certificate = authority.issue(&["localhost"], Validity::long());
    let verifier = Verifier::new(platform(), Some(certificate.fingerprint()));
    let host = ServerName::try_from("localhost").unwrap();
    let at = |secs| UnixTime::since_unix_epoch(Duration::from_secs(secs));
    let after = at(days(5 * 365 + 1));
    let verdict = verifier.verify_server_cert(&certificate.der, &[], &host, &[], after);
    assert_eq!(refused(verdict).0.reason, RefusalReason::Expired);
}

/// The platform's other verdicts stand, such as a certificate that its issuer revoked.
#[test]
fn only_a_refused_certificate_can_be_trusted() {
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

    let certificate = TestAuthority::new().issue(&["localhost"], Validity::long());
    for error in [
        rustls::Error::InvalidCertificate(CertificateError::Revoked),
        rustls::Error::General("no roots".into()),
    ] {
        let verifier = Verifier::new(
            Arc::new(Platform(error.clone())),
            Some(certificate.fingerprint()),
        );
        let verdict = verify(&verifier, &certificate, "localhost");
        assert_eq!(verdict.unwrap_err(), error);
    }
    let unknown = rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer);
    let verifier = Verifier::new(Arc::new(Platform(unknown)), Some(certificate.fingerprint()));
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
