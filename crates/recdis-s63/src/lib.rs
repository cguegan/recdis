//! The IHO S-63 data protection scheme, edition 1.2, in open code.
//!
//! S-63 protects ENCs in three steps:
//!
//! 1. Each installation has a hardware identifier (HW_ID). The data
//!    supplier issues **cell permits** for it, one per cell, holding the
//!    cell's two keys encrypted with the HW_ID and a check value.
//! 2. With the HW_ID, a permit gives the **cell key** (5 bytes).
//! 3. The cell file is a ZIP archive encrypted with Blowfish under the cell
//!    key. Decrypting and unzipping gives the plain S-57 file.
//!
//! All of this is published in S-63. The one secret is the manufacturer
//! key (M_KEY), which turns the user permit into the HW_ID. It is never in
//! this crate: following ADR 0006, an approved build runs this code inside
//! the closed provider process that holds the M_KEY and the HW_ID. In open
//! builds the HW_ID can be given directly, which is what the S-64 test data
//! needs (its permits are issued for the published test HW_ID `12345`).

use std::collections::HashMap;

pub mod certificate;
pub mod producer;
pub mod signature;

pub use certificate::SaCertificate;
pub use signature::{PublicKey, SignatureFile, signature_file_name};

use blowfish::Blowfish;
use blowfish::cipher::generic_array::GenericArray;
use blowfish::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use recdis_protection::{
    CellDecryptor, CellId, PermitReport, ProtectionError, looks_like_plain_iso8211,
};

/// A hardware identifier: five characters, for example `12345`.
#[derive(Clone, PartialEq, Eq)]
pub struct HwId([u8; 5]);

impl std::fmt::Debug for HwId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Not shown: S-63 asks systems to keep the HW_ID protected.
        f.write_str("HwId(..)")
    }
}

impl HwId {
    /// Reads a hardware identifier: five ASCII characters.
    pub fn parse(s: &str) -> Option<Self> {
        let b = s.trim().as_bytes();
        (b.len() == 5 && b.iter().all(u8::is_ascii_alphanumeric)).then(|| {
            let mut a = [0; 5];
            a.copy_from_slice(b);
            Self(a)
        })
    }

    /// The Blowfish key S-63 derives from the HW_ID: its five characters
    /// followed by the first one again.
    fn key(&self) -> [u8; 6] {
        let h = self.0;
        [h[0], h[1], h[2], h[3], h[4], h[0]]
    }
}

/// One cell permit, as read from a `PERMIT.TXT` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellPermit {
    /// Cell name, for example `GB61021A`.
    pub cell: String,
    /// Expiry date of the subscription, `YYYYMMDD`.
    pub expiry: String,
    /// First encrypted cell key.
    eck1: [u8; 8],
    /// Second encrypted cell key (used when the producer changes keys).
    eck2: [u8; 8],
    /// Encrypted check value.
    check: [u8; 8],
    /// The 48 characters the check value covers.
    checked_text: String,
    /// Service level indicator: 0 subscription, 1 single purchase.
    pub service_level: String,
    /// Edition of the cell the permit was issued for.
    pub edition: String,
    /// Data server code, for example `GB`.
    pub data_server: String,
    /// Free comment.
    pub comment: String,
}

fn hex8(s: &str) -> Option<[u8; 8]> {
    if s.len() != 16 {
        return None;
    }
    let mut out = [0; 8];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

impl CellPermit {
    /// Reads one permit line: 64 characters (cell name, expiry date, two
    /// encrypted keys, check value) and then the comma-separated service
    /// level, edition, data server and comment.
    pub fn parse(line: &str) -> Result<Self, ProtectionError> {
        let bad = |why: &str| ProtectionError::PermitFormat(format!("{why}: {line}"));
        let line = line.trim();
        let (head, rest) = line.split_once(',').unwrap_or((line, ""));
        if head.len() != 64 || !head.is_ascii() {
            return Err(bad("a permit is 64 characters before its first comma"));
        }
        let cell = &head[..8];
        let expiry = &head[8..16];
        if !cell.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(bad("the cell name is not 8 letters or digits"));
        }
        if !expiry.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad("the expiry date is not YYYYMMDD"));
        }
        let mut fields = rest.split(',');
        let mut next = || fields.next().unwrap_or("").trim().to_string();
        Ok(Self {
            cell: cell.to_string(),
            expiry: expiry.to_string(),
            eck1: hex8(&head[16..32]).ok_or_else(|| bad("the first key is not hexadecimal"))?,
            eck2: hex8(&head[32..48]).ok_or_else(|| bad("the second key is not hexadecimal"))?,
            check: hex8(&head[48..64]).ok_or_else(|| bad("the check value is not hexadecimal"))?,
            checked_text: head[..48].to_string(),
            service_level: next(),
            edition: next(),
            data_server: next(),
            comment: next(),
        })
    }

    /// Checks the permit against a hardware identifier: the check value is
    /// the CRC-32 of the first 48 characters, padded to a Blowfish block
    /// and encrypted with the HW_ID key.
    pub fn is_valid_for(&self, hw: &HwId) -> bool {
        let crc = crc32fast::hash(self.checked_text.as_bytes());
        let mut block = [4u8; 8];
        block[..4].copy_from_slice(&crc.to_be_bytes());
        encrypt(&hw.key(), &mut block);
        block == self.check
    }

    /// The two cell keys, decrypted with the HW_ID. Each is 5 bytes,
    /// padded with three bytes of 3 inside its encrypted block.
    pub fn cell_keys(&self, hw: &HwId) -> Result<[[u8; 5]; 2], ProtectionError> {
        if !self.is_valid_for(hw) {
            return Err(ProtectionError::PermitInvalid);
        }
        let key = |eck: [u8; 8]| {
            let mut b = eck;
            decrypt(&hw.key(), &mut b);
            let mut k = [0; 5];
            k.copy_from_slice(&b[..5]);
            k
        };
        Ok([key(self.eck1), key(self.eck2)])
    }

    /// Whether the subscription has ended on a date (`YYYYMMDD`). S-63
    /// still lets the mariner use the cell, with a warning.
    pub fn expired_on(&self, today: &str) -> bool {
        self.expiry.as_str() < today
    }
}

/// A `PERMIT.TXT` file: its header and its cell permits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PermitFile {
    /// `:DATE` header value.
    pub date: String,
    /// `:VERSION` header value; S-63 1.2 permits are version 2.
    pub version: String,
    /// The ENC permits.
    pub permits: Vec<CellPermit>,
    /// ENC permit lines that are not in the S-63 format, with the reason.
    pub malformed: Vec<(String, ProtectionError)>,
}

impl PermitFile {
    /// Reads a permit file. Lines between `:ENC` and the next `:` header
    /// are ENC permits.
    pub fn parse(text: &str) -> Result<Self, ProtectionError> {
        let mut out = Self::default();
        let mut in_enc = false;
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if let Some(h) = line.strip_prefix(':') {
                let (tag, value) = h.split_once(' ').unwrap_or((h, ""));
                in_enc = tag == "ENC";
                match tag {
                    "DATE" => out.date = value.trim().to_string(),
                    "VERSION" => out.version = value.trim().to_string(),
                    _ => {}
                }
            } else if in_enc {
                match CellPermit::parse(line) {
                    Ok(p) => out.permits.push(p),
                    Err(e) => out.malformed.push((line.to_string(), e)),
                }
            }
        }
        if out.version.is_empty() {
            return Err(ProtectionError::PermitFormat(
                "the permit file has no :VERSION header".into(),
            ));
        }
        if out.version != "2" {
            return Err(ProtectionError::PermitFormat(format!(
                "permit file version {} (S-63 1.2 needs version 2)",
                out.version
            )));
        }
        Ok(out)
    }
}

/// Today's date as `YYYYMMDD` (UTC), from the system clock.
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (y, m, d) = civil_from_days(i64::try_from(secs / 86_400).unwrap_or(0));
    format!("{y:04}{m:02}{d:02}")
}

/// Year, month and day of a day count from 1970-01-01 (proleptic
/// Gregorian; H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn cipher(key: &[u8]) -> Blowfish {
    Blowfish::new_from_slice(key).expect("Blowfish takes keys of 4 to 56 bytes")
}

fn encrypt(key: &[u8], block: &mut [u8; 8]) {
    cipher(key).encrypt_block(GenericArray::from_mut_slice(block));
}

fn decrypt(key: &[u8], block: &mut [u8; 8]) {
    cipher(key).decrypt_block(GenericArray::from_mut_slice(block));
}

/// Decrypts an S-63 cell file with a cell key and unzips it. `None` when
/// the result is not the expected ZIP archive (a wrong key).
pub fn decrypt_cell(key: &[u8; 5], bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.len().is_multiple_of(8) || bytes.is_empty() {
        return None;
    }
    let c = cipher(key);
    let mut plain = bytes.to_vec();
    for chunk in plain.chunks_exact_mut(8) {
        c.decrypt_block(GenericArray::from_mut_slice(chunk));
    }
    unzip_first(&plain)
}

fn le16(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(
        b.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn le32(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)).ok()
}

/// The first file of a ZIP archive (an S-63 cell archive holds one).
fn unzip_first(zip: &[u8]) -> Option<Vec<u8>> {
    if zip.get(..4)? != b"PK\x03\x04" {
        return None;
    }
    let method = le16(zip, 8)?;
    let packed = le32(zip, 18)?;
    let size = le32(zip, 22)?;
    let start = 30 + le16(zip, 26)? + le16(zip, 28)?;
    let data = zip.get(start..)?;
    let out = match method {
        0 => data.get(..size)?.to_vec(),
        8 => {
            let data = if packed > 0 {
                data.get(..packed)?
            } else {
                data
            };
            miniz_oxide::inflate::decompress_to_vec(data).ok()?
        }
        _ => return None,
    };
    (size == 0 || out.len() == size).then_some(out)
}

/// A protection provider that decrypts S-63 cells with a known HW_ID.
pub struct S63Decryptor {
    hw: HwId,
    /// The scheme administrator's public key, when installed.
    sa_key: Option<PublicKey>,
    /// Permits by cell, newest last. Older permits are kept: cells
    /// installed under an earlier key still open after a supplier moves
    /// to a new key.
    permits: HashMap<String, Vec<CellPermit>>,
}

impl std::fmt::Debug for S63Decryptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S63Decryptor")
            .field("cells", &self.permits.len())
            .finish_non_exhaustive()
    }
}

impl S63Decryptor {
    /// A provider for an installation's hardware identifier.
    pub fn new(hw: HwId) -> Self {
        Self {
            hw,
            sa_key: None,
            permits: HashMap::new(),
        }
    }

    /// Installs the scheme administrator's public key (the text of
    /// `IHO.PUB`). From then on, cells are authenticated on import.
    pub fn install_sa_key(&mut self, text: &str) -> Result<(), ProtectionError> {
        self.sa_key = Some(PublicKey::parse(text)?);
        Ok(())
    }

    /// Installs the scheme administrator's key from its self-signed
    /// certificate (the bytes of `IHO.CRT`). A certificate that is damaged
    /// or not signed by its own key is refused and the installed key is
    /// kept. The certificate is returned so that its validity can be shown.
    pub fn install_sa_certificate(&mut self, der: &[u8]) -> Result<SaCertificate, ProtectionError> {
        let cert = SaCertificate::parse(der)?;
        self.sa_key = Some(cert.key.clone());
        Ok(cert)
    }

    /// Installs a scheme administrator key already read and checked.
    pub fn install_sa_key_checked(&mut self, key: PublicKey) {
        self.sa_key = Some(key);
    }

    /// The installed scheme administrator key, if any.
    pub fn sa_key(&self) -> Option<&PublicKey> {
        self.sa_key.as_ref()
    }

    /// The newest installed permit for a cell.
    pub fn permit(&self, cell: &str) -> Option<&CellPermit> {
        self.permits.get(cell).and_then(|v| v.last())
    }
}

impl CellDecryptor for S63Decryptor {
    fn name(&self) -> &str {
        "S-63"
    }

    fn install_permits(&mut self, permit_file: &str) -> Result<usize, ProtectionError> {
        Ok(self.install_permits_report(permit_file)?.installed.len())
    }

    /// Installs the ENC permits of a permit file. A file without a version
    /// 2 header is refused as a whole. Each permit is then checked on its
    /// own: one not in the S-63 format, or whose check value fails for
    /// this HW_ID, is refused and the others are installed. A permit
    /// replaces the one installed for the same cell. An expired
    /// subscription installs with a warning, as S-63 lets the mariner keep
    /// using the cell.
    fn install_permits_report(
        &mut self,
        permit_file: &str,
    ) -> Result<PermitReport, ProtectionError> {
        let file = PermitFile::parse(permit_file)?;
        let mut report = PermitReport {
            refused: file.malformed,
            ..PermitReport::default()
        };
        if file.permits.is_empty() && report.refused.is_empty() {
            report
                .warnings
                .push("the permit file holds no ENC permits".into());
        }
        let today = today();
        for p in file.permits {
            if !p.is_valid_for(&self.hw) {
                report
                    .refused
                    .push((p.cell.clone(), ProtectionError::PermitInvalid));
                continue;
            }
            if p.expired_on(&today) {
                report.warnings.push(format!(
                    "{}: the subscription expired on {}; the cell can still be used",
                    p.cell, p.expiry
                ));
            }
            report.installed.push(p.cell.clone());
            let held = self.permits.entry(p.cell.clone()).or_default();
            held.retain(|old| *old != p);
            held.push(p);
        }
        Ok(report)
    }

    fn authenticate(
        &self,
        _cell: &CellId,
        bytes: &[u8],
        signature: Option<&str>,
    ) -> Result<(), ProtectionError> {
        let Some(sa) = &self.sa_key else {
            return Ok(());
        };
        let text = signature.ok_or(ProtectionError::SignatureMissing)?;
        SignatureFile::parse(text)?.authenticate(sa, bytes)
    }

    fn authenticates(&self) -> bool {
        self.sa_key.is_some()
    }

    fn decrypt(&self, cell: &CellId, bytes: &[u8]) -> Result<Vec<u8>, ProtectionError> {
        if looks_like_plain_iso8211(bytes) {
            return Ok(bytes.to_vec());
        }
        let permits = self
            .permits
            .get(&cell.name.to_ascii_uppercase())
            .filter(|v| !v.is_empty())
            .ok_or(ProtectionError::NoPermit)?;
        // The newest permit's two keys first, then those of older permits.
        for permit in permits.iter().rev() {
            for k in permit.cell_keys(&self.hw)? {
                if let Some(plain) = decrypt_cell(&k, bytes) {
                    return Ok(plain);
                }
            }
        }
        Err(ProtectionError::DecryptionFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A permit from the S-63 test data set, issued for the published test
    // HW_ID 12345 (not chart data: a name, a date and three keys).
    const PERMIT: &str = "GB61021A201212311F3EC4E525FFFCEC1F3EC4E525FFFCEC0BEAB565CF876CD0,0,1,GB,";

    fn hw(s: &str) -> HwId {
        HwId::parse(s).expect("hw id")
    }

    #[test]
    fn checks_a_permit_against_the_hardware_id() {
        let p = CellPermit::parse(PERMIT).expect("permit");
        assert_eq!(p.cell, "GB61021A");
        assert_eq!(p.expiry, "20121231");
        assert!(p.is_valid_for(&hw("12345")));
        assert!(!p.is_valid_for(&hw("12348")));
        assert_eq!(
            p.cell_keys(&hw("12348")),
            Err(ProtectionError::PermitInvalid)
        );
        let keys = p.cell_keys(&hw("12345")).expect("keys");
        assert_eq!(keys[0], [0x56, 0xbf, 0x2e, 0x1f, 0xc3]);
        assert!(p.expired_on("20260101"));
    }

    #[test]
    fn refuses_malformed_permits() {
        // Test 2b of S-64: a 7-character cell name.
        assert!(matches!(
            CellPermit::parse(
                "GB1000120181231517C1E9A4BCF3826517C1E9A4BCF3826760CD6BA8AAEE1A0,0,1,GB,"
            ),
            Err(ProtectionError::PermitFormat(_))
        ));
        assert!(matches!(
            PermitFile::parse(":DATE 20120422 14:11\n:VERSION 1\n:ENC\n"),
            Err(ProtectionError::PermitFormat(_))
        ));
    }

    #[test]
    fn dates_from_day_counts() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_424), (2025, 12, 2));
        assert_eq!(today().len(), 8);
    }

    #[test]
    fn installs_good_permits_and_reports_the_rest() {
        let mut d = S63Decryptor::new(hw("12345"));
        let file = format!(
            ":DATE 20120422 14:11\n:VERSION 2\n:ENC\n{PERMIT}\nGB1000120181231517C1E9A4BCF3826517C1E9A4BCF3826760CD6BA8AAEE1A0,0,1,GB,\n"
        );
        let r = d.install_permits_report(&file).expect("report");
        assert_eq!(r.installed, ["GB61021A"]);
        assert_eq!(r.refused.len(), 1);
        assert!(r.warnings[0].contains("expired"));
        assert!(d.permit("GB61021A").is_some());
    }

    #[test]
    fn round_trips_a_zipped_cell() {
        // A stored (uncompressed) one-file archive, encrypted with a key.
        let body = b"00241 D     00025   3404\x1e";
        let mut zip = b"PK\x03\x04".to_vec();
        zip.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let n = u32::try_from(body.len()).expect("len").to_le_bytes();
        zip.extend_from_slice(&n);
        zip.extend_from_slice(&n);
        zip.extend_from_slice(&[1, 0, 0, 0, b'X']);
        zip.extend_from_slice(body);
        while !zip.len().is_multiple_of(8) {
            zip.push(0);
        }
        let key = [1, 2, 3, 4, 5];
        let c = cipher(&key);
        for chunk in zip.chunks_exact_mut(8) {
            c.encrypt_block(GenericArray::from_mut_slice(chunk));
        }
        assert_eq!(decrypt_cell(&key, &zip).as_deref(), Some(&body[..]));
        assert_eq!(decrypt_cell(&[9, 9, 9, 9, 9], &zip), None);
    }
}
