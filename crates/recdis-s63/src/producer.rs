//! The data server's side of S-63, for building test sets: encrypting a
//! cell file with a cell key and writing a cell permit for a hardware
//! identifier.
//!
//! Recdis uses it to make encrypted test data from free unencrypted ENCs
//! (for example NOAA cells) with its own keys. Such a set decrypts with
//! the hardware identifier it was made for, but it carries no signature
//! from an IHO-approved data server, so it loads only when cells are not
//! authenticated (no IHO key installed). It is test data, never a chart
//! service.

use crate::{HwId, encrypt};

/// Wraps bytes in a ZIP archive with one stored (uncompressed) entry, as
/// S-63 compresses a cell before encryption. Stored entries are valid
/// ZIP and keep this code free of a compressor.
fn zip_stored(name: &str, data: &[u8]) -> Vec<u8> {
    let crc = crc32fast::hash(data);
    let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
    let name_len = u16::try_from(name.len()).unwrap_or(u16::MAX);
    let mut z = Vec::with_capacity(data.len() + 128);
    // Local file header.
    z.extend_from_slice(b"PK\x03\x04");
    z.extend_from_slice(&20u16.to_le_bytes()); // version needed
    z.extend_from_slice(&0u16.to_le_bytes()); // flags
    z.extend_from_slice(&0u16.to_le_bytes()); // method: stored
    z.extend_from_slice(&0u32.to_le_bytes()); // time and date
    z.extend_from_slice(&crc.to_le_bytes());
    z.extend_from_slice(&size.to_le_bytes());
    z.extend_from_slice(&size.to_le_bytes());
    z.extend_from_slice(&name_len.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(name.as_bytes());
    let local_at = 0u32;
    z.extend_from_slice(data);
    // Central directory.
    let central_at = u32::try_from(z.len()).unwrap_or(u32::MAX);
    z.extend_from_slice(b"PK\x01\x02");
    z.extend_from_slice(&20u16.to_le_bytes());
    z.extend_from_slice(&20u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u32.to_le_bytes());
    z.extend_from_slice(&crc.to_le_bytes());
    z.extend_from_slice(&size.to_le_bytes());
    z.extend_from_slice(&size.to_le_bytes());
    z.extend_from_slice(&name_len.to_le_bytes());
    z.extend_from_slice(&[0; 12]); // extra, comment, disk, attributes
    z.extend_from_slice(&0u32.to_le_bytes()); // external attributes
    z.extend_from_slice(&local_at.to_le_bytes());
    z.extend_from_slice(name.as_bytes());
    let central_len = u32::try_from(z.len()).unwrap_or(u32::MAX) - central_at;
    z.extend_from_slice(b"PK\x05\x06");
    z.extend_from_slice(&[0; 4]);
    z.extend_from_slice(&1u16.to_le_bytes());
    z.extend_from_slice(&1u16.to_le_bytes());
    z.extend_from_slice(&central_len.to_le_bytes());
    z.extend_from_slice(&central_at.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z
}

/// Encrypts a cell file as S-63 delivers it: zipped, padded to whole
/// Blowfish blocks, encrypted in ECB mode with the 5-byte cell key.
pub fn encrypt_cell(key: &[u8; 5], file_name: &str, plain: &[u8]) -> Vec<u8> {
    let mut data = zip_stored(file_name, plain);
    let pad = (8 - data.len() % 8) % 8;
    data.extend(std::iter::repeat_n(0u8, pad));
    for chunk in data.chunks_exact_mut(8) {
        let mut block = [0u8; 8];
        block.copy_from_slice(chunk);
        encrypt(key, &mut block);
        chunk.copy_from_slice(&block);
    }
    data
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

/// A cell permit line for a hardware identifier: cell name, expiry date
/// (`YYYYMMDD`), the cell key encrypted twice (both key slots hold the
/// same key), and the check value; then service level 0, the edition,
/// the data server code and a comment.
pub fn permit_line(
    hw: &HwId,
    cell: &str,
    expiry: &str,
    key: &[u8; 5],
    edition: u32,
    data_server: &str,
) -> String {
    let mut eck = [3u8; 8];
    eck[..5].copy_from_slice(key);
    encrypt(&hw.key(), &mut eck);
    let head = format!("{cell}{expiry}{}{}", hex(&eck), hex(&eck));
    let crc = crc32fast::hash(head.as_bytes());
    let mut check = [4u8; 8];
    check[..4].copy_from_slice(&crc.to_be_bytes());
    encrypt(&hw.key(), &mut check);
    format!(
        "{head}{},0,{edition},{data_server},Recdis test permit",
        hex(&check)
    )
}

/// A whole permit file holding the given permit lines.
pub fn permit_file(date: &str, lines: &[String]) -> String {
    let mut s = format!(":DATE {date} 00:00\r\n:VERSION 2\r\n:ENC\r\n");
    for l in lines {
        s.push_str(l);
        s.push_str("\r\n");
    }
    s.push_str(":ECS\r\n");
    s
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{CellPermit, PermitFile, decrypt_cell};

    #[test]
    fn round_trip_through_the_reader() {
        let hw = HwId::parse("12345").unwrap();
        let key = [0x11, 0x22, 0x33, 0x44, 0x55];
        let plain = b"0001 not really ISO 8211, any bytes do".repeat(9);
        let enc = encrypt_cell(&key, "US5TEST1.000", &plain);
        assert_eq!(enc.len() % 8, 0);
        assert_eq!(decrypt_cell(&key, &enc).unwrap(), plain);
        assert!(decrypt_cell(&[9, 9, 9, 9, 9], &enc).is_none());

        let line = permit_line(&hw, "US5TEST1", "20301231", &key, 3, "US");
        let p = CellPermit::parse(&line).unwrap();
        assert!(p.is_valid_for(&hw));
        assert!(!p.is_valid_for(&HwId::parse("54321").unwrap()));
        assert_eq!(p.cell_keys(&hw).unwrap(), [key, key]);
        let file = PermitFile::parse(&permit_file("20261203", &[line])).unwrap();
        assert_eq!(file.permits.len(), 1);
    }
}
