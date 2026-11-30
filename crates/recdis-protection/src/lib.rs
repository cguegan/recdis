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
            Self::IntegrityCheckFailed => f.write_str("decrypted cell failed its integrity check"),
            Self::ProviderUnavailable(why) => write!(f, "protection provider unavailable: {why}"),
        }
    }
}

impl std::error::Error for ProtectionError {}

/// Turns cell files as delivered into plain ISO 8211 bytes.
pub trait CellDecryptor: Send + Sync {
    /// Short name shown to the mariner, for example "Unencrypted only".
    fn name(&self) -> &str;

    /// Installs cell permits (the contents of a `PERMIT.TXT` file).
    fn install_permits(&mut self, permit_file: &str) -> Result<usize, ProtectionError>;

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
