//! The scheme administrator's certificate (`IHO.CRT`).
//!
//! The IHO publishes its S-63 public key twice: as text (`IHO.PUB`) and
//! as a self-signed X.509 certificate (`IHO.CRT`, DER encoded, DSA with
//! SHA-1). Exchange sets carry both, so an installation can take a new
//! scheme administrator key from a set. A certificate is accepted only
//! when its own key verifies its signature: a damaged file, or one whose
//! key was changed, is refused.
//!
//! This is a small reader for that one certificate form, not a general
//! X.509 library: it reads the DER structure, the validity dates, the
//! DSA key, and checks the self-signature.

use num_bigint::BigUint;
use recdis_protection::ProtectionError;
use sha1::{Digest, Sha1};

use crate::signature::PublicKey;

/// DER object identifier of DSA with SHA-1 (1.2.840.10040.4.3).
const DSA_WITH_SHA1: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x38, 0x04, 0x03];
/// DER object identifier of a DSA key (1.2.840.10040.4.1).
const DSA: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x38, 0x04, 0x01];
/// The older OIW object identifier of a DSA key (1.3.14.3.2.12).
const DSA_OIW: &[u8] = &[0x2B, 0x0E, 0x03, 0x02, 0x0C];

/// A self-signed scheme administrator certificate whose signature checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaCertificate {
    /// The scheme administrator's public key.
    pub key: PublicKey,
    /// First day of validity, `YYYYMMDD`.
    pub not_before: String,
    /// Last day of validity, `YYYYMMDD`.
    pub not_after: String,
    /// The subject's common name, for example "IHO S-63 Scheme
    /// Administrator".
    pub common_name: String,
}

fn bad(why: impl Into<String>) -> ProtectionError {
    ProtectionError::SaCertificateInvalid(why.into())
}

/// One DER element: its tag, its whole encoding, and its contents.
#[derive(Clone, Copy)]
struct Tlv<'a> {
    tag: u8,
    whole: &'a [u8],
    body: &'a [u8],
}

/// Reads the DER element at the start of `bytes`; returns it and what
/// follows it.
fn tlv(bytes: &[u8]) -> Result<(Tlv<'_>, &[u8]), ProtectionError> {
    let short = || bad("the certificate is cut short");
    let tag = *bytes.first().ok_or_else(short)?;
    let first = *bytes.get(1).ok_or_else(short)?;
    let (len, head) = if first < 0x80 {
        (usize::from(first), 2)
    } else {
        let n = usize::from(first & 0x7F);
        if n == 0 || n > 4 {
            return Err(bad("a DER length is not definite"));
        }
        let digits = bytes.get(2..2 + n).ok_or_else(short)?;
        let len = digits
            .iter()
            .fold(0usize, |a, &b| (a << 8) | usize::from(b));
        (len, 2 + n)
    };
    let end = head.checked_add(len).ok_or_else(short)?;
    let whole = bytes.get(..end).ok_or_else(short)?;
    Ok((
        Tlv {
            tag,
            whole,
            body: &whole[head..],
        },
        &bytes[end..],
    ))
}

/// The elements of a constructed element's contents, which must fill it
/// exactly.
fn children(body: &[u8]) -> Result<Vec<Tlv<'_>>, ProtectionError> {
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        let (t, r) = tlv(rest)?;
        out.push(t);
        rest = r;
    }
    Ok(out)
}

fn expect<'a>(t: Option<&Tlv<'a>>, tag: u8, what: &str) -> Result<Tlv<'a>, ProtectionError> {
    t.filter(|t| t.tag == tag)
        .copied()
        .ok_or_else(|| bad(format!("{what} is missing or malformed")))
}

const SEQUENCE: u8 = 0x30;
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OID: u8 = 0x06;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;

fn integer(t: Option<&Tlv<'_>>, what: &str) -> Result<BigUint, ProtectionError> {
    Ok(BigUint::from_bytes_be(expect(t, INTEGER, what)?.body))
}

/// The contents of a BIT STRING with no unused bits.
fn bits<'a>(t: Option<&Tlv<'a>>, what: &str) -> Result<&'a [u8], ProtectionError> {
    let body = expect(t, BIT_STRING, what)?.body;
    match body.split_first() {
        Some((0, rest)) => Ok(rest),
        _ => Err(bad(format!("{what} is not a whole number of bytes"))),
    }
}

/// The algorithm identifier's object identifier.
fn algorithm<'a>(
    t: Option<&Tlv<'a>>,
    what: &str,
) -> Result<(&'a [u8], Vec<Tlv<'a>>), ProtectionError> {
    let parts = children(expect(t, SEQUENCE, what)?.body)?;
    let oid = expect(parts.first(), OID, what)?.body;
    Ok((oid, parts))
}

/// A UTCTime or GeneralizedTime as `YYYYMMDD`.
fn date(t: Option<&Tlv<'_>>) -> Result<String, ProtectionError> {
    let t = t.ok_or_else(|| bad("a validity date is missing"))?;
    let text = std::str::from_utf8(t.body).map_err(|_| bad("a validity date is not text"))?;
    let digits = |s: &str| s.len() >= 6 && s.bytes().take(6).all(|b| b.is_ascii_digit());
    match t.tag {
        UTC_TIME if digits(text) => {
            let yy: u32 = text[..2].parse().unwrap_or(0);
            let century = if yy < 50 { 20 } else { 19 };
            Ok(format!("{century}{}", &text[..6]))
        }
        GENERALIZED_TIME if text.len() >= 8 && digits(text) && digits(&text[2..]) => {
            Ok(text[..8].to_string())
        }
        _ => Err(bad("a validity date is malformed")),
    }
}

/// The common name (2.5.4.3) of a distinguished name, if it has one.
fn common_name(name: &Tlv<'_>) -> String {
    const CN: &[u8] = &[0x55, 0x04, 0x03];
    let Ok(sets) = children(name.body) else {
        return String::new();
    };
    for set in sets {
        for atv in children(set.body).unwrap_or_default() {
            let Ok(parts) = children(atv.body) else {
                continue;
            };
            if let [oid, value] = parts.as_slice()
                && oid.tag == OID
                && oid.body == CN
            {
                return String::from_utf8_lossy(value.body).into_owned();
            }
        }
    }
    String::new()
}

impl SaCertificate {
    /// Reads a DER-encoded scheme administrator certificate and checks that
    /// it is self-signed: its issuer is its subject and its own key
    /// verifies its signature. The validity dates are read but not
    /// checked; see [`SaCertificate::expired_on`].
    pub fn parse(der: &[u8]) -> Result<Self, ProtectionError> {
        let (cert, rest) = tlv(der)?;
        if cert.tag != SEQUENCE || !rest.is_empty() {
            return Err(bad("the file is not one DER certificate"));
        }
        let top = children(cert.body)?;
        let [tbs, sig_alg, sig] = top.as_slice() else {
            return Err(bad("a certificate has three parts"));
        };
        let tbs = expect(Some(tbs), SEQUENCE, "the signed part")?;
        let (oid, _) = algorithm(Some(sig_alg), "the signature algorithm")?;
        if oid != DSA_WITH_SHA1 {
            return Err(bad("the certificate is not signed with DSA and SHA-1"));
        }
        let sig = children(bits(Some(sig), "the signature")?)?;
        let sig = children(expect(sig.first(), SEQUENCE, "the signature")?.body)?;
        let r = integer(sig.first(), "the signature R")?;
        let s = integer(sig.get(1), "the signature S")?;

        let mut fields = children(tbs.body)?;
        // An explicit version ([0]) comes first in version 2 and 3
        // certificates.
        if fields.first().is_some_and(|f| f.tag == 0xA0) {
            fields.remove(0);
        }
        // serial, signature, issuer, validity, subject, key, extensions...
        let issuer = expect(fields.get(2), SEQUENCE, "the issuer")?;
        let validity = children(expect(fields.get(3), SEQUENCE, "the validity")?.body)?;
        let subject = expect(fields.get(4), SEQUENCE, "the subject")?;
        let spki = children(expect(fields.get(5), SEQUENCE, "the public key")?.body)?;
        let (key_oid, alg) = algorithm(spki.first(), "the key algorithm")?;
        if key_oid != DSA && key_oid != DSA_OIW {
            return Err(bad("the certificate key is not a DSA key"));
        }
        let params = children(expect(alg.get(1), SEQUENCE, "the DSA parameters")?.body)?;
        let y = children(bits(spki.get(1), "the public key")?)?;
        let key = PublicKey::new(
            integer(params.first(), "DSA p")?,
            integer(params.get(1), "DSA q")?,
            integer(params.get(2), "DSA g")?,
            integer(y.first(), "DSA y")?,
        )
        .map_err(|_| bad("the certificate's DSA key is not valid"))?;

        if issuer.whole != subject.whole {
            return Err(bad("the certificate is not self-signed"));
        }
        let digest: [u8; 20] = Sha1::digest(tbs.whole).into();
        if !key.verifies(&digest, &r, &s) {
            return Err(bad(
                "its signature does not verify with its own key: the file is damaged or was changed",
            ));
        }
        Ok(Self {
            key,
            not_before: date(validity.first())?,
            not_after: date(validity.get(1))?,
            common_name: common_name(&subject),
        })
    }

    /// Whether the certificate's validity ended before `today`
    /// (`YYYYMMDD`).
    pub fn expired_on(&self, today: &str) -> bool {
        self.not_after.as_str() < today
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_der_lengths() {
        let (t, rest) = tlv(&[0x02, 0x01, 0x05, 0xFF]).unwrap();
        assert_eq!((t.tag, t.body, rest), (0x02, &[5u8][..], &[0xFF][..]));
        let mut long = vec![0x04, 0x81, 0x80];
        long.extend([7u8; 0x80]);
        let (t, _) = tlv(&long).unwrap();
        assert_eq!(t.body.len(), 0x80);
        assert!(tlv(&[0x02, 0x05, 0x01]).is_err());
    }

    #[test]
    fn reads_dates() {
        let utc = Tlv {
            tag: UTC_TIME,
            whole: &[],
            body: b"030901092456Z",
        };
        assert_eq!(date(Some(&utc)).unwrap(), "20030901");
        let generalized = Tlv {
            tag: GENERALIZED_TIME,
            whole: &[],
            body: b"20330303125824Z",
        };
        assert_eq!(date(Some(&generalized)).unwrap(), "20330303");
    }

    /// A certificate made for these tests with OpenSSL (1024-bit DSA,
    /// 160-bit q, SHA-1, self-signed, as the IHO's). Its private key was
    /// thrown away.
    const TEST_CRT: &[u8] = include_bytes!("../tests/data/test-sa.crt");

    #[test]
    fn reads_a_self_signed_certificate() {
        let c = SaCertificate::parse(TEST_CRT).unwrap();
        assert_eq!(c.common_name, "Recdis test scheme administrator");
        assert_eq!(
            (c.not_before.as_str(), c.not_after.as_str()),
            ("20261202", "20361129")
        );
        assert!(!c.expired_on("20300101"));
        assert!(c.expired_on("20361130"));
    }

    #[test]
    fn refuses_a_changed_or_cut_certificate() {
        // A byte of the key's y, inside the signed part.
        let mut changed = TEST_CRT.to_vec();
        let i = changed.len() - 60;
        changed[i] ^= 1;
        assert!(SaCertificate::parse(&changed).is_err());
        // One byte lost, as in S-64 test 4e.
        let mut cut = TEST_CRT.to_vec();
        cut.remove(changed.len() - 60);
        assert!(SaCertificate::parse(&cut).is_err());
        assert!(SaCertificate::parse(&TEST_CRT[..TEST_CRT.len() - 1]).is_err());
    }

    #[test]
    fn refuses_what_is_not_a_certificate() {
        for bytes in [&b""[..], b"// BIG p\n", &[0x30, 0x03, 0x02, 0x01, 0x01]] {
            assert!(matches!(
                SaCertificate::parse(bytes),
                Err(ProtectionError::SaCertificateInvalid(_))
            ));
        }
    }
}
