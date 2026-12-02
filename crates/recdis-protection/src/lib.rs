//! Open interface for chart data protection.
//!
//! S-63 (and later the S-100 Part 15 scheme) needs a manufacturer key that
//! must stay secret, so decryption lives in a separate, closed provider. The
//! open code only knows this trait. The default provider shipped here accepts
//! unencrypted cells and refuses encrypted ones with a clear reason.

use core::fmt;

/// Identifies one edition and update of one cell.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CellId {
    /// Cell name, for example `US5MA22M`.
    pub name: String,
    /// Edition number.
    pub edition: u32,
    /// Update number, 0 for the base cell.
    pub update: u32,
}

/// Why a cell could not be made readable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectionError {
    /// The cell is encrypted and this provider cannot decrypt it.
    EncryptedNotSupported,
    /// No cell permit is installed for this cell.
    NoPermit,
    /// The permit for this cell has expired.
    PermitExpired,
    /// The permit was issued for another installation.
    WrongHardwareId,
    /// The permit file or a permit in it is not in the S-63 format.
    PermitFormat(String),
    /// The permit's check value does not match: it is damaged, or it was
    /// issued for another installation.
    PermitInvalid,
    /// The cell did not decrypt with the keys of its permit.
    DecryptionFailed,
    /// The cell has no signature file.
    SignatureMissing,
    /// The signature file or the scheme administrator key is not in the
    /// expected format.
    SignatureFormat(String),
    /// The scheme administrator's certificate (`IHO.CRT`) is damaged, not
    /// in the expected form, or not signed by its own key.
    SaCertificateInvalid(String),
    /// The data server's key is not signed by the scheme administrator
    /// (its certificate is invalid).
    DataServerNotAuthenticated,
    /// The cell's signature does not match: the file was changed after
    /// the data server signed it.
    CellNotAuthenticated,
    /// The decrypted data failed its integrity check.
    IntegrityCheckFailed,
    /// The provider is unreachable or answered with an unknown message.
    ProviderUnavailable(String),
}

impl fmt::Display for ProtectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EncryptedNotSupported => {
                f.write_str("cell is encrypted and no S-63 provider is installed")
            }
            Self::NoPermit => f.write_str("no permit installed for this cell"),
            Self::PermitExpired => f.write_str("the permit for this cell has expired"),
            Self::WrongHardwareId => f.write_str("permit was issued for another installation"),
            Self::PermitFormat(why) => write!(f, "cell permit format is incorrect: {why}"),
            Self::PermitInvalid => f.write_str(
                "cell permit is invalid: its check value is wrong or it is for another installation",
            ),
            Self::DecryptionFailed => {
                f.write_str("decryption failed: the cell does not open with its permit keys")
            }
            Self::SignatureMissing => f.write_str("the cell has no signature file"),
            Self::SignatureFormat(why) => write!(f, "signature format is incorrect: {why}"),
            Self::SaCertificateInvalid(why) => {
                write!(f, "the scheme administrator certificate is invalid: {why}")
            }
            Self::DataServerNotAuthenticated => f.write_str(
                "the data server certificate is not signed by the scheme administrator",
            ),
            Self::CellNotAuthenticated => {
                f.write_str("the cell signature is invalid: the file is not as the data server signed it")
            }
            Self::IntegrityCheckFailed => f.write_str("decrypted cell failed its integrity check"),
            Self::ProviderUnavailable(why) => write!(f, "protection provider unavailable: {why}"),
        }
    }
}

impl std::error::Error for ProtectionError {}

/// What installing a permit file did, permit by permit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PermitReport {
    /// Cells whose permits were installed.
    pub installed: Vec<String>,
    /// Permits that were refused (the permit line, or the cell name when
    /// it could be read) and why.
    pub refused: Vec<(String, ProtectionError)>,
    /// Warnings on installed permits, for example an expired subscription.
    pub warnings: Vec<String>,
}

/// Turns cell files as delivered into plain ISO 8211 bytes.
pub trait CellDecryptor: Send + Sync {
    /// Short name shown to the mariner, for example "Unencrypted only".
    fn name(&self) -> &str;

    /// Installs cell permits (the contents of a `PERMIT.TXT` file).
    fn install_permits(&mut self, permit_file: &str) -> Result<usize, ProtectionError>;

    /// Installs cell permits and says what happened to each one. The
    /// default gives only the count from `install_permits`.
    fn install_permits_report(
        &mut self,
        permit_file: &str,
    ) -> Result<PermitReport, ProtectionError> {
        let n = self.install_permits(permit_file)?;
        Ok(PermitReport {
            installed: vec![String::new(); n],
            ..PermitReport::default()
        })
    }

    /// Checks a cell file as delivered against its signature file (the
    /// text of the file, `None` when there is none). The default accepts
    /// every cell: only a provider with a scheme administrator key can
    /// authenticate.
    fn authenticate(
        &self,
        _cell: &CellId,
        _bytes: &[u8],
        _signature: Option<&str>,
    ) -> Result<(), ProtectionError> {
        Ok(())
    }

    /// Whether `authenticate` really checks signatures.
    fn authenticates(&self) -> bool {
        false
    }

    /// Returns the plain bytes of one cell file.
    fn decrypt(&self, cell: &CellId, bytes: &[u8]) -> Result<Vec<u8>, ProtectionError>;
}

/// Default provider: passes unencrypted cells, refuses encrypted ones.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnencryptedOnly;

/// True when `bytes` start like a plain ISO 8211 record (five digits, then `3L` or ` D`/` R`).
pub fn looks_like_plain_iso8211(bytes: &[u8]) -> bool {
    match bytes.get(..7) {
        Some(h) => h[..5].iter().all(u8::is_ascii_digit) && matches!(h[6], b'L' | b'D' | b'R'),
        None => false,
    }
}

impl CellDecryptor for UnencryptedOnly {
    fn name(&self) -> &str {
        "Unencrypted only"
    }

    fn install_permits(&mut self, _permit_file: &str) -> Result<usize, ProtectionError> {
        Err(ProtectionError::EncryptedNotSupported)
    }

    fn decrypt(&self, _cell: &CellId, bytes: &[u8]) -> Result<Vec<u8>, ProtectionError> {
        if looks_like_plain_iso8211(bytes) {
            Ok(bytes.to_vec())
        } else {
            Err(ProtectionError::EncryptedNotSupported)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell() -> CellId {
        CellId {
            name: "TEST0001".into(),
            edition: 1,
            update: 0,
        }
    }

    #[test]
    fn passes_plain_cells() {
        let plain = b"00241 D     00025   3404\x1e";
        assert_eq!(
            UnencryptedOnly.decrypt(&cell(), plain).as_deref(),
            Ok(&plain[..])
        );
    }

    #[test]
    fn refuses_encrypted_cells() {
        let junk = [0x8au8, 0x13, 0xff, 0x00, 0x42, 0x99, 0x10, 0x01];
        assert_eq!(
            UnencryptedOnly.decrypt(&cell(), &junk),
            Err(ProtectionError::EncryptedNotSupported)
        );
    }
}
