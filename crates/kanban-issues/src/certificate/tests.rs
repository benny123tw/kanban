use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::*;
use crate::connection::tests::server::TlsServer;

pub(crate) const DAY: u64 = 24 * 60 * 60;

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Seconds since 1970, `days` from now
pub(crate) fn days(days: i64) -> u64 {
    now_secs().saturating_add_signed(days * DAY as i64)
}

/// A certificate authority that exists only in a test. Nothing on the Mac trusts it, and its key stays in memory.
pub(crate) struct TestAuthority {
    key: TestKey,
    pub der: CertificateDer<'static>,
}

/// A leaf certificate for a test server, with its key
pub(crate) struct TestCertificate {
    pub der: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
}

impl TestCertificate {
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.der)
    }

    pub fn trusted(&self) -> TrustedCertificate {
        Leaf::parse(&self.der).unwrap().refused().certificate
    }

    /// A server on this machine that shows this certificate, and answers every request with `body`
    pub fn serve(&self, body: &str) -> TlsServer {
        TlsServer::new(self.der.clone(), self.key.clone_key(), body)
    }
}

pub(crate) struct Validity {
    /// Seconds since 1970
    pub from: u64,
    pub to: u64,
}

impl Validity {
    /// For 5 years, which macOS calls too long
    pub fn long() -> Self {
        Self {
            from: days(-1),
            to: days(5 * 365),
        }
    }

    /// For 300 days, which macOS allows
    pub fn short() -> Self {
        Self {
            from: days(-1),
            to: days(300),
        }
    }
}

impl TestAuthority {
    pub const NAME: &str = "Kanban Test CA";

    pub fn new() -> Self {
        let key = TestKey::new();
        let validity = Validity {
            from: days(-1),
            to: days(3650),
        };
        let own_name = name(Self::NAME);
        let der = sign(
            &own_name,
            &own_name,
            &validity,
            &key,
            &key,
            &ca_extensions(),
        );
        Self { key, der }
    }

    /// For `names`, which are DNS names or IP addresses
    pub fn issue(&self, names: &[&str], validity: Validity) -> TestCertificate {
        let common_name = names.first().copied().unwrap_or("Kanban test server");
        self.issue_named(common_name, names, validity)
    }

    /// With the common name `common_name` and the alternative names `names`
    pub fn issue_named(
        &self,
        common_name: &str,
        names: &[&str],
        validity: Validity,
    ) -> TestCertificate {
        let mut extensions = leaf_extensions();
        if !names.is_empty() {
            extensions.push(alternative_names(names));
        }
        self.issue_with(common_name, extensions, validity)
    }

    fn issue_with(
        &self,
        common_name: &str,
        extensions: Vec<Vec<u8>>,
        validity: Validity,
    ) -> TestCertificate {
        let key = TestKey::new();
        let subject = name(common_name);
        let der = sign(
            &subject,
            &name(Self::NAME),
            &validity,
            &key,
            &self.key,
            &extensions,
        );
        TestCertificate {
            der,
            key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.pkcs8)),
        }
    }
}

struct TestKey {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
}

impl TestKey {
    fn new() -> Self {
        let random = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
        let pkcs8 = pkcs8.as_ref().to_vec();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &pkcs8, &random);
        Self {
            pair: pair.unwrap(),
            pkcs8,
        }
    }

    fn public_key_info(&self) -> Vec<u8> {
        const EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
        const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
        let algorithm = sequence(&[tlv(OBJECT_ID, EC_PUBLIC_KEY), tlv(OBJECT_ID, P256)]);
        let key = [&[0][..], self.pair.public_key().as_ref()].concat();
        sequence(&[algorithm, tlv(0x03, &key)])
    }
}

const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];

fn sign(
    subject: &[u8],
    issuer: &[u8],
    validity: &Validity,
    key: &TestKey,
    signer: &TestKey,
    extensions: &[Vec<u8>],
) -> CertificateDer<'static> {
    let random = SystemRandom::new();
    let mut serial = [0; 8];
    random.fill(&mut serial).unwrap();
    serial[0] = serial[0] & 0x7f | 0x01;
    let algorithm = sequence(&[tlv(OBJECT_ID, ECDSA_SHA256)]);
    let fields = sequence(&[
        tlv(VERSION, &tlv(INTEGER, &[2])),
        tlv(INTEGER, &serial),
        algorithm.clone(),
        issuer.to_vec(),
        sequence(&[time_of(validity.from), time_of(validity.to)]),
        subject.to_vec(),
        key.public_key_info(),
        tlv(EXTENSIONS, &sequence(extensions)),
    ]);
    let signature = signer.pair.sign(&random, &fields).unwrap();
    let signature = [&[0][..], signature.as_ref()].concat();
    CertificateDer::from(sequence(&[fields, algorithm, tlv(0x03, &signature)]))
}

const KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];

/// A CA that signs certificates
fn ca_extensions() -> Vec<Vec<u8>> {
    const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
    let is_ca = sequence(&[tlv(BOOLEAN, &[0xff])]);
    vec![
        extension(BASIC_CONSTRAINTS, true, is_ca),
        extension(KEY_USAGE, true, tlv(0x03, &[0x01, 0x06])),
    ]
}

/// macOS wants a server certificate to say that it is one.
fn leaf_extensions() -> Vec<Vec<u8>> {
    const EXTENDED_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x25];
    const SERVER_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
    let server_auth = sequence(&[tlv(OBJECT_ID, SERVER_AUTH)]);
    vec![
        extension(KEY_USAGE, true, tlv(0x03, &[0x07, 0x80])),
        extension(EXTENDED_KEY_USAGE, false, server_auth),
    ]
}

fn alternative_names(names: &[&str]) -> Vec<u8> {
    let names: Vec<_> = names
        .iter()
        .map(|name| match name.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => tlv(IP_ADDRESS, &ip.octets()),
            Ok(IpAddr::V6(ip)) => tlv(IP_ADDRESS, &ip.octets()),
            Err(_) => tlv(DNS_NAME, name.as_bytes()),
        })
        .collect();
    extension(SUBJECT_ALT_NAME, false, sequence(&names))
}

fn extension(id: &[u8], critical: bool, value: Vec<u8>) -> Vec<u8> {
    let critical = if critical {
        tlv(BOOLEAN, &[0xff])
    } else {
        Vec::new()
    };
    sequence(&[tlv(OBJECT_ID, id), critical, tlv(OCTET_STRING, &value)])
}

fn name(common_name: &str) -> Vec<u8> {
    let attribute = sequence(&[
        tlv(OBJECT_ID, COMMON_NAME),
        tlv(0x0c, common_name.as_bytes()),
    ]);
    sequence(&[tlv(SET, &attribute)])
}

fn time_of(unix_secs: u64) -> Vec<u8> {
    let days = (unix_secs / DAY) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = (month_from_march + 2) % 12 + 1;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let seconds = unix_secs % DAY;
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let clock = format!("{month:02}{day:02}{hour:02}{minute:02}{second:02}Z");
    match year {
        1950..2050 => tlv(UTC_TIME, format!("{:02}{clock}", year % 100).as_bytes()),
        _ => tlv(GENERALIZED_TIME, format!("{year:04}{clock}").as_bytes()),
    }
}

fn sequence(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(SEQUENCE, &parts.concat())
}

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len();
    let mut element = vec![tag];
    match u8::try_from(length) {
        Ok(short @ 0..0x80) => element.push(short),
        Ok(byte) => element.extend([0x81, byte]),
        Err(_) => element.extend([0x82, (length >> 8) as u8, length as u8]),
    }
    element.extend_from_slice(content);
    element
}

fn dns(host: &str) -> ServerName<'static> {
    ServerName::try_from(host.to_owned()).unwrap()
}

fn read(certificate: &TestCertificate) -> Leaf {
    Leaf::parse(&certificate.der).unwrap()
}

#[test]
fn a_certificate_names_its_alternative_names_and_not_its_common_name() {
    let authority = TestAuthority::new();
    let names = ["jira.acme.test", "*.dev.acme.test", "10.0.0.5", "::1"];
    let certificate = authority.issue_named("Jira", &names, Validity::short());
    let leaf = read(&certificate);
    for (host, named) in [
        ("jira.acme.test", true),
        ("JIRA.Acme.Test.", true),
        ("web.dev.acme.test", true),
        ("dev.acme.test", false),
        ("a.web.dev.acme.test", false),
        ("acme.test", false),
        ("Jira", false),
        ("10.0.0.5", true),
        ("10.0.0.6", false),
        ("::1", true),
    ] {
        let host = ServerName::try_from(host).unwrap();
        assert_eq!(leaf.names(&host), named, "{host:?}");
    }
    let refused = leaf.refused();
    assert_eq!(refused.issued_to, names);
    assert_eq!(refused.issued_by, TestAuthority::NAME);
    assert_eq!(refused.certificate.sha256, certificate.fingerprint());
}

#[test]
fn without_alternative_names_the_common_name_names_the_server() {
    let authority = TestAuthority::new();
    let certificate = authority.issue_named("Jira.Acme.Test", &[], Validity::short());
    let leaf = read(&certificate);
    assert!(leaf.names(&dns("jira.acme.test")));
    assert!(!leaf.names(&dns("git.acme.test")));
    assert!(!leaf.names(&ServerName::try_from("10.0.0.5").unwrap()));
    assert_eq!(leaf.refused().issued_to, ["Jira.Acme.Test"]);

    let certificate = authority.issue_named("*.acme.test", &[], Validity::short());
    assert!(read(&certificate).names(&dns("jira.acme.test")));
}

#[test]
fn alternative_names_without_a_host_still_hide_the_common_name() {
    const EMAIL: u8 = 0x81;
    let email = sequence(&[tlv(EMAIL, b"jira@acme.test")]);
    let mut extensions = leaf_extensions();
    extensions.push(extension(SUBJECT_ALT_NAME, false, email));
    let authority = TestAuthority::new();
    let certificate = authority.issue_with("jira.acme.test", extensions, Validity::short());
    let leaf = read(&certificate);
    assert!(!leaf.names(&dns("jira.acme.test")));
    assert!(leaf.refused().issued_to.is_empty());
}

#[test]
fn a_certificate_with_an_extension_twice_is_not_read() {
    let authority = TestAuthority::new();
    let once = alternative_names(&["jira.acme.test"]);
    let mut extensions = leaf_extensions();
    extensions.extend([once.clone(), once.clone()]);
    let twice = authority.issue_with("jira.acme.test", extensions, Validity::short());
    assert!(Leaf::parse(&twice.der).is_none());
    let mut extensions = [leaf_extensions(), leaf_extensions()].concat();
    extensions.push(once);
    let twice = authority.issue_with("jira.acme.test", extensions, Validity::short());
    assert!(Leaf::parse(&twice.der).is_none());
}

#[test]
fn a_wildcard_names_one_label_below_a_name_with_a_dot() {
    for (pattern, host, named) in [
        ("*.acme.test", "jira.acme.test", true),
        ("*.acme.test", "acme.test", false),
        ("*.acme.test", ".acme.test", false),
        ("*.acme.test", "a.b.acme.test", false),
        ("*.test", "acme.test", false),
        ("j*.acme.test", "jira.acme.test", false),
        ("jira.acme.test.", "jira.acme.test", true),
    ] {
        assert_eq!(matches_dns_name(pattern, host), named, "{pattern} {host}");
    }
}

#[test]
fn the_dates_are_those_of_the_certificate() {
    let authority = TestAuthority::new();
    for (from, to) in [
        // 2024-03-01 and 2029-03-01, both UTCTime
        (1_709_251_200, 1_867_017_600),
        // 1970-01-01 as UTCTime, and 2050-01-01 07:08:09 as GeneralizedTime
        (0, 2_524_633_689),
    ] {
        let validity = Validity { from, to };
        let certificate = authority.issue(&["jira.acme.test"], validity);
        let dates = certificate.trusted();
        assert_eq!(
            (dates.not_before_ms, dates.not_after_ms),
            (from * 1000, to * 1000)
        );
        let leaf = read(&certificate);
        assert!(leaf.is_valid_at(UnixTime::since_unix_epoch(Duration::from_secs(to))));
        assert!(!leaf.is_valid_at(UnixTime::since_unix_epoch(Duration::from_secs(to + 1))));
    }
    let before_1970 = (tlv(UTC_TIME, b"500101000000Z"), Some(0));
    let leap_day = (
        tlv(GENERALIZED_TIME, b"20280229120000Z"),
        Some(1_835_438_400_000),
    );
    for (element, ms) in [
        before_1970,
        leap_day,
        (tlv(UTC_TIME, b"491231235959Z"), Some(2_524_607_999_000)),
        (tlv(UTC_TIME, b"2401010000Z"), None),
        (tlv(UTC_TIME, b"240101000000+0100"), None),
        (tlv(UTC_TIME, b"241301000000Z"), None),
        (tlv(UTC_TIME, b"24+101000000Z"), None),
        (tlv(INTEGER, b"240101000000Z"), None),
    ] {
        let mut der = Der(&element);
        assert_eq!(time(der.next().unwrap()), ms, "{element:?}");
    }
}

#[test]
fn a_text_of_a_certificate_has_no_control_or_invisible_characters() {
    let authority = TestAuthority::new();
    let names = ["a\u{1b}[31mb.acme.test", "c\u{202e}d.acme.test"];
    let certificate = authority.issue_named("x\u{7}y", &names, Validity::short());
    let refused = read(&certificate).refused();
    assert_eq!(refused.issued_to, ["a[31mb.acme.test", "cd.acme.test"]);
    let certificate = authority.issue_named("x\u{7}y", &[], Validity::short());
    assert_eq!(read(&certificate).refused().issued_to, ["xy"]);

    for (element, read) in [
        (tlv(0x14, &[b'M', 0xfc, b'n']), "Mün"),
        (tlv(0x1e, &[0, b'A', 0x65, 0xe5]), "A日"),
        (tlv(0x13, b"Acme"), "Acme"),
    ] {
        let mut der = Der(&element);
        assert_eq!(text(der.next().unwrap()).unwrap(), read);
    }
}

#[test]
fn what_is_not_a_certificate_is_not_read() {
    let authority = TestAuthority::new();
    let der = authority.issue(&["jira.acme.test"], Validity::short()).der;
    for cut in [0, 1, 2, 10, der.len() / 2, der.len() - 1] {
        assert!(Leaf::parse(&der[..cut]).is_none(), "{cut}");
    }
    assert!(Leaf::parse(&[0x30, 0x80, 0, 0]).is_none());
    assert!(Leaf::parse(&[0x30, 0x85, 0, 0, 0, 0, 1, 0]).is_none());
    assert!(Leaf::parse(&der).is_some());
}

#[test]
fn bytes_that_are_nearly_a_certificate_never_panic() {
    let authority = TestAuthority::new();
    let names = ["jira.acme.test", "*.dev.acme.test", "10.0.0.5", "::1"];
    let der = authority
        .issue_named("Jira", &names, Validity::long())
        .der
        .to_vec();
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let hosts = [
        dns("jira.acme.test"),
        ServerName::try_from("10.0.0.5").unwrap(),
    ];
    for _ in 0..100_000 {
        let mut bytes = der.clone();
        for _ in 0..next() % 4 + 1 {
            let at = (next() as usize) % bytes.len();
            match next() % 3 {
                0 => bytes[at] = next() as u8,
                1 => {
                    bytes.remove(at);
                }
                _ => bytes.insert(at, next() as u8),
            }
        }
        if let Some(leaf) = Leaf::parse(&bytes) {
            for host in &hosts {
                leaf.names(host);
            }
            leaf.is_valid_at(UnixTime::now());
            leaf.refused();
        }
    }
}
