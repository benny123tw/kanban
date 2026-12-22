//! What Kanban reads from a server's leaf certificate: the names, the issuer, the dates, and the SHA-256. A certificate
//! comes from the server before anything proves who that is, so every text in it is untrusted.

use std::net::IpAddr;

use kanban_core::issues::{Fingerprint, TrustedCertificate};
use rustls::pki_types::{ServerName, UnixTime};

use crate::connection::one_line;

const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const INTEGER: u8 = 0x02;
const BOOLEAN: u8 = 0x01;
const OCTET_STRING: u8 = 0x04;
const OBJECT_ID: u8 = 0x06;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;
const VERSION: u8 = 0xa0;
const ISSUER_UNIQUE_ID: u8 = 0x81;
const SUBJECT_UNIQUE_ID: u8 = 0x82;
const EXTENSIONS: u8 = 0xa3;
const DNS_NAME: u8 = 0x82;
const IP_ADDRESS: u8 = 0x87;

const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const ORGANIZATION: &[u8] = &[0x55, 0x04, 0x0a];
const SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];

/// A server's certificate that macOS refused, as the user sees it before trusting it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedCertificate {
    /// Its alternative names, or its common name when it has none
    pub issued_to: Vec<String>,
    /// The common name of the issuer, or its organization. Empty when it has neither.
    pub issued_by: String,
    /// What the connection keeps when the user trusts it
    pub certificate: TrustedCertificate,
}

/// A leaf certificate as Kanban reads it
pub(crate) struct Leaf {
    pub fingerprint: Fingerprint,
    not_before_ms: u64,
    not_after_ms: u64,
    common_name: Option<String>,
    issuer: String,
    /// Whether it has the extension of alternative names, even an empty one
    has_alternative_names: bool,
    dns_names: Vec<String>,
    ip_addresses: Vec<IpAddr>,
}

impl Leaf {
    /// None when it isn't a certificate in DER.
    pub fn parse(der: &[u8]) -> Option<Self> {
        let mut certificate = Der(Der(der).take(SEQUENCE)?);
        let mut fields = Der(certificate.take(SEQUENCE)?);
        fields.take(VERSION);
        fields.take(INTEGER)?;
        fields.take(SEQUENCE)?;
        let issuer = fields.take(SEQUENCE)?;
        let mut validity = Der(fields.take(SEQUENCE)?);
        let not_before_ms = time(validity.next()?)?;
        let not_after_ms = time(validity.next()?)?;
        let subject = fields.take(SEQUENCE)?;
        fields.take(SEQUENCE)?;
        fields.take(ISSUER_UNIQUE_ID);
        fields.take(SUBJECT_UNIQUE_ID);
        let mut leaf = Self {
            fingerprint: Fingerprint::of(der),
            not_before_ms,
            not_after_ms,
            common_name: attribute(subject, COMMON_NAME),
            issuer: attribute(issuer, COMMON_NAME)
                .or_else(|| attribute(issuer, ORGANIZATION))
                .unwrap_or_default(),
            has_alternative_names: false,
            dns_names: Vec::new(),
            ip_addresses: Vec::new(),
        };
        if let Some(extensions) = fields.take(EXTENSIONS) {
            leaf.read_extensions(Der(extensions).take(SEQUENCE)?)?;
        }
        Some(leaf)
    }

    /// None when an extension comes twice, which RFC 5280 forbids and macOS refuses.
    fn read_extensions(&mut self, extensions: &[u8]) -> Option<()> {
        let mut extensions = Der(extensions);
        let mut ids = Vec::new();
        while let Some(extension) = extensions.take(SEQUENCE) {
            let mut extension = Der(extension);
            let id = extension.take(OBJECT_ID)?;
            if ids.contains(&id) {
                return None;
            }
            ids.push(id);
            extension.take(BOOLEAN);
            let value = extension.take(OCTET_STRING)?;
            if id != SUBJECT_ALT_NAME {
                continue;
            }
            self.has_alternative_names = true;
            let mut names = Der(Der(value).take(SEQUENCE)?);
            while let Some((tag, name)) = names.next() {
                match (tag, name.len()) {
                    (DNS_NAME, _) => self.dns_names.push(String::from_utf8_lossy(name).into()),
                    (IP_ADDRESS, 4) => self
                        .ip_addresses
                        .push(<[u8; 4]>::try_from(name).ok()?.into()),
                    (IP_ADDRESS, 16) => self
                        .ip_addresses
                        .push(<[u8; 16]>::try_from(name).ok()?.into()),
                    _ => {}
                }
            }
        }
        Some(())
    }

    /// Whether it lacks the extension of alternative names, so that its common name names the server. macOS no longer
    /// reads the common name, but an older certificate authority may still issue such certificates.
    fn names_by_common_name(&self) -> bool {
        !self.has_alternative_names
    }

    /// Whether it is a certificate for `host`, with at most one `*` for the first label of a name
    pub fn names(&self, host: &ServerName<'_>) -> bool {
        match host {
            ServerName::DnsName(host) => {
                let host = host.as_ref().trim_end_matches('.');
                let patterns = if self.names_by_common_name() {
                    self.common_name.as_slice()
                } else {
                    &self.dns_names
                };
                patterns
                    .iter()
                    .any(|pattern| matches_dns_name(pattern, host))
            }
            ServerName::IpAddress(ip) => self.ip_addresses.contains(&IpAddr::from(*ip)),
            _ => false,
        }
    }

    pub fn is_valid_at(&self, now: UnixTime) -> bool {
        (self.not_before_ms..=self.not_after_ms).contains(&ms(now))
    }

    pub fn is_not_valid_yet(&self, now: UnixTime) -> bool {
        ms(now) < self.not_before_ms
    }

    pub fn refused(&self) -> RefusedCertificate {
        let issued_to: Vec<String> = if self.names_by_common_name() {
            self.common_name.iter().cloned().collect()
        } else {
            let addresses = self.ip_addresses.iter().map(IpAddr::to_string);
            self.dns_names.iter().cloned().chain(addresses).collect()
        };
        let issued_to = issued_to.iter().map(|name| one_line(name));
        RefusedCertificate {
            issued_to: issued_to.filter(|name| !name.is_empty()).collect(),
            issued_by: one_line(&self.issuer),
            certificate: TrustedCertificate {
                sha256: self.fingerprint,
                not_before_ms: self.not_before_ms,
                not_after_ms: self.not_after_ms,
            },
        }
    }
}

fn ms(time: UnixTime) -> u64 {
    time.as_secs().saturating_mul(1000)
}

fn matches_dns_name(pattern: &str, host: &str) -> bool {
    let pattern = pattern.trim_end_matches('.');
    match pattern.strip_prefix("*.") {
        // A pattern such as `*.com` would name every host under a top-level domain.
        Some(parent) => {
            parent.contains('.')
                && host.split_once('.').is_some_and(|(label, rest)| {
                    !label.is_empty() && rest.eq_ignore_ascii_case(parent)
                })
        }
        None => pattern.eq_ignore_ascii_case(host),
    }
}

/// The text of the first attribute with `id` in a name
fn attribute(name: &[u8], id: &[u8]) -> Option<String> {
    let mut parts = Der(name);
    while let Some(part) = parts.take(SET) {
        let mut attributes = Der(part);
        while let Some(attribute) = attributes.take(SEQUENCE) {
            let mut attribute = Der(attribute);
            if attribute.take(OBJECT_ID)? == id {
                return text(attribute.next()?);
            }
        }
    }
    None
}

/// UTF8String, PrintableString, IA5String, and VisibleString hold UTF-8 or a part of it. TeletexString is read as
/// Latin-1, which is what certificate authorities put there, and BMPString is UTF-16.
fn text((tag, bytes): (u8, &[u8])) -> Option<String> {
    match tag {
        0x0c | 0x13 | 0x16 | 0x1a => Some(String::from_utf8_lossy(bytes).into_owned()),
        0x14 => Some(bytes.iter().copied().map(char::from).collect()),
        0x1e => {
            let units = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]));
            let chars = char::decode_utf16(units);
            Some(
                chars
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect(),
            )
        }
        _ => None,
    }
}

/// Milliseconds since 1970, or 0 for a time before it. The forms are those that RFC 5280 allows: UTCTime as
/// `YYMMDDHHMMSSZ` for the years 1950 to 2049, and GeneralizedTime as `YYYYMMDDHHMMSSZ`.
fn time((tag, bytes): (u8, &[u8])) -> Option<u64> {
    let digits = std::str::from_utf8(bytes).ok()?.strip_suffix('Z')?;
    let year_digits = match tag {
        UTC_TIME => 2,
        GENERALIZED_TIME => 4,
        _ => return None,
    };
    if digits.len() != year_digits + 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = |at: usize, len: usize| digits[at..at + len].parse::<i64>().ok();
    let year = match (tag, number(0, year_digits)?) {
        (UTC_TIME, year) if year >= 50 => 1900 + year,
        (UTC_TIME, year) => 2000 + year,
        (_, year) => year,
    };
    let at = year_digits;
    let (month, day) = (number(at, 2)?, number(at + 2, 2)?);
    let (hour, minute, second) = (number(at + 4, 2)?, number(at + 6, 2)?, number(at + 8, 2)?);
    let valid = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 61;
    if !valid {
        return None;
    }
    let seconds = days_since_1970(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    Some(u64::try_from(seconds).unwrap_or(0) * 1000)
}

/// From the civil calendar, as in Howard Hinnant's `days_from_civil`
fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// One element at a time of DER, the encoding of certificates
struct Der<'a>(&'a [u8]);

impl<'a> Der<'a> {
    /// The tag and the content of the next element
    fn next(&mut self) -> Option<(u8, &'a [u8])> {
        let (&tag, rest) = self.0.split_first()?;
        let (&first, rest) = rest.split_first()?;
        let (length, rest) = match first {
            0..=0x7f => (usize::from(first), rest),
            0x81..=0x84 => {
                let (length, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
                let length = length
                    .iter()
                    .fold(0, |n: usize, &b| n << 8 | usize::from(b));
                (length, rest)
            }
            _ => return None,
        };
        let (content, rest) = rest.split_at_checked(length)?;
        self.0 = rest;
        Some((tag, content))
    }

    /// The content of the next element when it has `tag`. Otherwise it stays the next one.
    fn take(&mut self, tag: u8) -> Option<&'a [u8]> {
        let mut ahead = Der(self.0);
        let (found, content) = ahead.next()?;
        (found == tag).then(|| {
            self.0 = ahead.0;
            content
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
