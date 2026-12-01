//! AIS messages in NMEA `VDM` sentences (ITU-R M.1371): the 6-bit payload
//! armour and the class A position report (message types 1, 2 and 3).

use crate::nmea;

/// Turns 6-bit values into payload characters.
fn armour(v: u8) -> char {
    char::from(if v < 40 { v + 48 } else { v + 56 })
}

fn unarmour(c: u8) -> Option<u8> {
    let v = c.checked_sub(48)?;
    let v = if v > 40 { v - 8 } else { v };
    (v < 64).then_some(v)
}

#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, value: u64, n: u32) {
        for i in (0..n).rev() {
            self.0.push((value >> i) & 1 == 1);
        }
    }

    fn put_signed(&mut self, value: i64, n: u32) {
        #[allow(clippy::cast_sign_loss)]
        self.put((value as u64) & ((1u64 << n) - 1), n);
    }

    fn payload(&self) -> (String, u8) {
        let fill = (6 - self.0.len() % 6) % 6;
        let mut s = String::new();
        for chunk in self.0.chunks(6) {
            let mut v = 0u8;
            for i in 0..6 {
                v = (v << 1) | u8::from(chunk.get(i).copied().unwrap_or(false));
            }
            s.push(armour(v));
        }
        #[allow(clippy::cast_possible_truncation)]
        (s, fill as u8)
    }
}

struct Reader<'a> {
    bits: &'a [bool],
    pos: usize,
}

impl Reader<'_> {
    fn get(&mut self, n: usize) -> Option<u64> {
        let s = self.bits.get(self.pos..self.pos + n)?;
        self.pos += n;
        Some(s.iter().fold(0, |v, &b| (v << 1) | u64::from(b)))
    }

    fn get_signed(&mut self, n: usize) -> Option<i64> {
        let v = self.get(n)?;
        #[allow(clippy::cast_possible_wrap)]
        let v = v as i64;
        Some(if v >> (n - 1) & 1 == 1 {
            v - (1 << n)
        } else {
            v
        })
    }
}

/// A class A position report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionReport {
    /// Message type: 1, 2 or 3.
    pub message_type: u8,
    /// MMSI.
    pub mmsi: u32,
    /// Navigational status, 0 under way using engine ... 15 not defined.
    pub nav_status: u8,
    /// Speed over ground in knots, `None` if not available.
    pub sog_kn: Option<f64>,
    /// Longitude in degrees, `None` if not available.
    pub lon: Option<f64>,
    /// Latitude in degrees, `None` if not available.
    pub lat: Option<f64>,
    /// Course over ground in degrees, `None` if not available.
    pub cog: Option<f64>,
    /// True heading in degrees, `None` if not available.
    pub heading: Option<u16>,
    /// UTC second of the report (60 if not available).
    pub second: u8,
}

impl PositionReport {
    /// The 28-character payload.
    pub fn payload(&self) -> String {
        let mut b = Bits::default();
        #[allow(clippy::cast_possible_truncation)]
        let round = |v: f64| v.round() as i64;
        b.put(u64::from(self.message_type), 6);
        b.put(0, 2); // repeat indicator
        b.put(u64::from(self.mmsi), 30);
        b.put(u64::from(self.nav_status), 4);
        b.put_signed(-128, 8); // rate of turn not available
        #[allow(clippy::cast_sign_loss)]
        b.put(
            self.sog_kn
                .map_or(1023, |s| round(s * 10.0).clamp(0, 1022) as u64),
            10,
        );
        b.put(0, 1); // position accuracy: low
        b.put_signed(self.lon.map_or(181 * 600_000, |v| round(v * 600_000.0)), 28);
        b.put_signed(self.lat.map_or(91 * 600_000, |v| round(v * 600_000.0)), 27);
        #[allow(clippy::cast_sign_loss)]
        b.put(
            self.cog
                .map_or(3600, |c| round(c * 10.0).rem_euclid(3600) as u64),
            12,
        );
        b.put(self.heading.map_or(511, |h| u64::from(h % 360)), 9);
        b.put(u64::from(self.second.min(63)), 6);
        b.put(0, 2); // manoeuvre indicator
        b.put(0, 3); // spare
        b.put(0, 1); // RAIM
        b.put(0, 19); // radio status
        b.payload().0
    }

    /// One `!AIVDM` sentence on channel A.
    pub fn sentence(&self) -> String {
        nmea::sentence(
            '!',
            "AIVDM",
            &[
                "1".into(),
                "1".into(),
                String::new(),
                "A".into(),
                self.payload(),
                "0".into(),
            ],
        )
    }

    /// Decodes a payload, `None` if it is not a type 1 to 3 report.
    pub fn decode(payload: &str) -> Option<Self> {
        let mut bits = Vec::with_capacity(payload.len() * 6);
        for c in payload.bytes() {
            let v = unarmour(c)?;
            for i in (0..6).rev() {
                bits.push((v >> i) & 1 == 1);
            }
        }
        let mut r = Reader {
            bits: &bits,
            pos: 0,
        };
        let message_type = u8::try_from(r.get(6)?).ok()?;
        if !(1..=3).contains(&message_type) {
            return None;
        }
        r.get(2)?;
        let mmsi = u32::try_from(r.get(30)?).ok()?;
        let nav_status = u8::try_from(r.get(4)?).ok()?;
        r.get(8)?;
        let sog = r.get(10)?;
        r.get(1)?;
        let lon = r.get_signed(28)?;
        let lat = r.get_signed(27)?;
        let cog = r.get(12)?;
        let heading = u16::try_from(r.get(9)?).ok()?;
        let second = u8::try_from(r.get(6)?).ok()?;
        #[allow(clippy::cast_precision_loss)]
        Some(Self {
            message_type,
            mmsi,
            nav_status,
            sog_kn: (sog != 1023).then(|| sog as f64 / 10.0),
            lon: (lon != 181 * 600_000).then(|| lon as f64 / 600_000.0),
            lat: (lat != 91 * 600_000).then(|| lat as f64 / 600_000.0),
            cog: (cog != 3600).then(|| cog as f64 / 10.0),
            heading: (heading != 511).then_some(heading),
            second,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_gpsd_documentation_example() {
        // From the gpsd AIVDM/AIVDO protocol decoding guide.
        let s = nmea::parse("!AIVDM,1,1,,B,177KQJ5000G?tO`K>RA1wUbN0TKH,0*5C").expect("valid");
        let r = PositionReport::decode(&s.fields[4]).expect("type 1");
        assert_eq!(r.message_type, 1);
        assert_eq!(r.mmsi, 477_553_000);
        assert_eq!(r.nav_status, 5);
        assert_eq!(r.sog_kn, Some(0.0));
        assert!((r.lon.expect("lon") + 122.345_833).abs() < 1e-5);
        assert!((r.lat.expect("lat") - 47.582_833).abs() < 1e-5);
        assert_eq!(r.cog, Some(51.0));
        assert_eq!(r.heading, Some(181));
        assert_eq!(r.second, 15);
    }

    #[test]
    fn encode_then_decode() {
        let r = PositionReport {
            message_type: 1,
            mmsi: 366_999_001,
            nav_status: 0,
            sog_kn: Some(12.3),
            lon: Some(-81.812_345),
            lat: Some(24.501_234),
            cog: Some(271.4),
            heading: Some(270),
            second: 42,
        };
        let s = r.sentence();
        let p = nmea::parse(&s).expect("valid sentence");
        assert_eq!(p.fields[4].len(), 28);
        let d = PositionReport::decode(&p.fields[4]).expect("decodes");
        assert_eq!(d.mmsi, r.mmsi);
        assert_eq!(d.sog_kn, Some(12.3));
        assert!((d.lon.expect("lon") - r.lon.expect("lon")).abs() < 2e-6);
        assert!((d.lat.expect("lat") - r.lat.expect("lat")).abs() < 2e-6);
        assert_eq!(d.cog, Some(271.4));
        assert_eq!(d.heading, Some(270));
        let none = PositionReport {
            sog_kn: None,
            lon: None,
            lat: None,
            cog: None,
            heading: None,
            ..r
        };
        let d = PositionReport::decode(&none.payload()).expect("decodes");
        assert_eq!(
            (d.sog_kn, d.lon, d.lat, d.cog, d.heading),
            (None, None, None, None, None)
        );
    }
}
