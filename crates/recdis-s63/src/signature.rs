//! S-63 authentication: DSA signatures over SHA-1.
//!
//! Each cell file comes with a signature file. Its first signature (R, S)
//! is the data server's, over the SHA-1 of the cell file as delivered
//! (encrypted). Its second is the scheme administrator's (the IHO), over
//! the SHA-1 of the data server's public key, which follows as text
//! (`// BIG p`, `q`, `g`, `y`). A cell is authentic when the scheme
//! administrator's public key verifies the second signature and the data
//! server's key, so vouched for, verifies the first.
//!
//! The signature file of a cell is named like the cell with its third
//! character, the usage band digit, turned into a letter: `1` to `I`, `6`
//! to `N` (`GB61021A.000` is signed by `GBN1021A.000`).

use num_bigint::BigUint;
use recdis_protection::ProtectionError;
use sha1::{Digest, Sha1};

/// A DSA public key: the domain parameters p, q, g and the key y.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey {
    p: BigUint,
    q: BigUint,
    g: BigUint,
    y: BigUint,
}

fn bad(why: impl Into<String>) -> ProtectionError {
    ProtectionError::SignatureFormat(why.into())
}

/// The hexadecimal number after a `//` comment line, up to its full stop.
fn number(text: &str) -> Option<BigUint> {
    let digits: String = text
        .split('.')
        .next()?
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| BigUint::parse_bytes(digits.as_bytes(), 16))
        .flatten()
}

/// The blocks of an S-63 key or signature file: each `// title` line and
/// the text after it, up to the next `//`.
fn blocks(text: &str) -> Vec<(String, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("//") {
        let after = &rest[start + 2..];
        let line_end = after.find('\n').unwrap_or(after.len());
        let title = after[..line_end].trim().to_ascii_lowercase();
        let body_start = (line_end + 1).min(after.len());
        let body_end = after[body_start..]
            .find("//")
            .map_or(after.len(), |i| body_start + i);
        out.push((title, &after[body_start..body_end]));
        rest = &after[body_end..];
    }
    out
}

impl PublicKey {
    /// Reads a public key in the S-63 text form (`// BIG p` … `// BIG y`),
    /// as in the scheme administrator's `IHO.PUB` file.
    pub fn parse(text: &str) -> Result<Self, ProtectionError> {
        let get = |name: &str| {
            blocks(text)
                .into_iter()
                .find(|(t, _)| t == &format!("big {name}"))
                .and_then(|(_, b)| number(b))
                .ok_or_else(|| bad(format!("no BIG {name} in the public key")))
        };
        Self::new(get("p")?, get("q")?, get("g")?, get("y")?)
    }

    /// A public key from its numbers, checked: q has 160 bits, g and y
    /// lie in the subgroup of order q. A damaged key (a digit lost or
    /// changed) fails these checks.
    pub fn new(p: BigUint, q: BigUint, g: BigUint, y: BigUint) -> Result<Self, ProtectionError> {
        let one = BigUint::from(1u8);
        if q.bits() != 160 || p <= one || g.modpow(&q, &p) != one {
            return Err(bad("the public key's DSA parameters do not fit together"));
        }
        if y <= one || y >= p || y.modpow(&q, &p) != one {
            return Err(bad(
                "the public key's value y does not fit its DSA parameters",
            ));
        }
        Ok(Self { p, q, g, y })
    }

    /// Verifies a DSA signature (r, s) over a SHA-1 digest.
    pub fn verifies(&self, digest: &[u8; 20], r: &BigUint, s: &BigUint) -> bool {
        let zero = BigUint::default();
        if *r == zero || *s == zero || r >= &self.q || s >= &self.q {
            return false;
        }
        // Fermat: s^(q-2) is the inverse of s modulo the prime q.
        let w = s.modpow(&(&self.q - 2u8), &self.q);
        let h = BigUint::from_bytes_be(digest);
        let u1 = (h * &w) % &self.q;
        let u2 = (r * &w) % &self.q;
        let v = (self.g.modpow(&u1, &self.p) * self.y.modpow(&u2, &self.p)) % &self.p % &self.q;
        &v == r
    }
}

fn sha1(bytes: &[u8]) -> [u8; 20] {
    Sha1::digest(bytes).into()
}

/// A cell's signature file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureFile {
    /// The data server's signature of the cell file.
    cell: (BigUint, BigUint),
    /// The scheme administrator's signature of the data server's key.
    server: (BigUint, BigUint),
    /// The data server's public key.
    server_key: PublicKey,
    /// Its text as signed: from `// BIG p` to the end of the file.
    server_key_text: Vec<u8>,
}

impl SignatureFile {
    /// Reads a signature file.
    pub fn parse(text: &str) -> Result<Self, ProtectionError> {
        let parts: Vec<BigUint> = blocks(text)
            .into_iter()
            .filter(|(t, _)| t.starts_with("signature part"))
            .map(|(_, b)| number(b).ok_or_else(|| bad("a signature part is not hexadecimal")))
            .collect::<Result<_, _>>()?;
        let [r1, s1, r2, s2] = <[BigUint; 4]>::try_from(parts)
            .map_err(|_| bad("a signature file holds two R and S pairs"))?;
        let start = text
            .find("// BIG p")
            .or_else(|| text.to_ascii_lowercase().find("// big p"))
            .ok_or_else(|| bad("no data server key in the signature file"))?;
        Ok(Self {
            cell: (r1, s1),
            server: (r2, s2),
            server_key: PublicKey::parse(&text[start..])?,
            server_key_text: text.as_bytes()[start..].to_vec(),
        })
    }

    /// Authenticates a cell file as delivered with the scheme
    /// administrator's public key.
    pub fn authenticate(&self, sa: &PublicKey, cell: &[u8]) -> Result<(), ProtectionError> {
        if !sa.verifies(&sha1(&self.server_key_text), &self.server.0, &self.server.1) {
            return Err(ProtectionError::DataServerNotAuthenticated);
        }
        if !self
            .server_key
            .verifies(&sha1(cell), &self.cell.0, &self.cell.1)
        {
            return Err(ProtectionError::CellNotAuthenticated);
        }
        Ok(())
    }
}

/// The name of a cell's signature file: the third character of the cell
/// file name, a digit, turned into the letter eight places after `A`
/// (`GB61021A.000` → `GBN1021A.000`). `None` for a name too short or
/// whose third character is not a digit.
pub fn signature_file_name(cell_file: &str) -> Option<String> {
    let mut chars: Vec<char> = cell_file.chars().collect();
    let d = chars.get(2)?.to_digit(10)?;
    chars[2] = char::from(b'H' + u8::try_from(d).ok()?);
    Some(chars.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_signature_files() {
        assert_eq!(
            signature_file_name("GB61021A.000").as_deref(),
            Some("GBN1021A.000")
        );
        assert_eq!(
            signature_file_name("GB100001.003").as_deref(),
            Some("GBI00001.003")
        );
        assert_eq!(signature_file_name("GBX"), None);
    }

    /// A small DSA key (p = 23, q = 11, g = 4, x = 7) signs a message by
    /// hand; verification must accept it and refuse a changed one.
    #[test]
    fn verifies_dsa() {
        let p = BigUint::from(23u8);
        let q = BigUint::from(11u8);
        let g = BigUint::from(4u8);
        let y = g.modpow(&BigUint::from(7u8), &p);
        let key = PublicKey { p, q, g, y };
        // h = 0 mod 11 from a digest of all zeros except ... use h = 3.
        let mut digest = [0u8; 20];
        digest[19] = 3;
        // k = 3: r = (4^3 mod 23) mod 11 = 64 mod 23 = 18 mod 11 = 7;
        // s = k^-1 (h + x r) = 4 * (3 + 49) mod 11 = 4 * 52 mod 11 = 208 mod 11 = 10.
        let (r, s) = (BigUint::from(7u8), BigUint::from(10u8));
        assert!(key.verifies(&digest, &r, &s));
        digest[19] = 4;
        assert!(!key.verifies(&digest, &r, &s));
    }

    #[test]
    fn refuses_malformed_signature_files() {
        assert!(matches!(
            SignatureFile::parse("// Signature part R:\n12.\n"),
            Err(ProtectionError::SignatureFormat(_))
        ));
    }
}
