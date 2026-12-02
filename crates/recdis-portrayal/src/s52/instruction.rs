//! Symbology instructions (S-52 Presentation Library Part I, section 9):
//! the `SY(...)`, `LS(...)`, `AC(...)` and other commands of a look-up
//! entry, separated by semicolons.

use std::fmt;

/// A line pattern of `LS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinePattern {
    /// Solid.
    Solid,
    /// Dashed: 3.6 mm dash, 1.8 mm gap.
    Dash,
    /// Dotted: 0.6 mm gap.
    Dot,
}

/// Where a symbol or pattern is turned to: a fixed angle or an attribute
/// whose value is the angle (usually `ORIENT`).
#[derive(Debug, Clone, PartialEq)]
pub enum Rotation {
    /// Degrees clockwise from true north.
    Degrees(f64),
    /// The value of this attribute.
    Attribute(String),
}

/// Text of a `TX` command: a literal or an attribute's value.
#[derive(Debug, Clone, PartialEq)]
pub enum TextSource {
    /// Literal text.
    Literal(String),
    /// The value of this attribute.
    Attribute(String),
}

/// Parameters shared by `TX` and `TE`.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    /// Horizontal justification: 1 centre, 2 right, 3 left.
    pub hjust: u8,
    /// Vertical justification: 1 bottom, 2 centre, 3 top.
    pub vjust: u8,
    /// Character spacing: 1 fit, 2 standard, 3 standard with word wrap.
    pub space: u8,
    /// Font style, weight, width and body size, for example `15110`.
    pub chars: String,
    /// Offset in units of the body size.
    pub x_offset: i32,
    /// Offset in units of the body size.
    pub y_offset: i32,
    /// Colour token.
    pub colour: String,
    /// Text group (viewing group for text, S-52 Part I 14.4).
    pub group: u32,
}

/// One command.
#[derive(Debug, Clone, PartialEq)]
pub enum Instruction {
    /// `SY`: a point symbol.
    Symbol {
        /// Symbol name, for example `BOYLAT13`.
        name: String,
        /// Rotation, if any.
        rotation: Option<Rotation>,
    },
    /// `LS`: a simple line.
    SimpleLine {
        /// Pattern.
        pattern: LinePattern,
        /// Width in units of 0.32 mm (1 to 8).
        width: u8,
        /// Colour token.
        colour: String,
    },
    /// `LC`: a complex line from the line style library.
    ComplexLine {
        /// Line style name.
        name: String,
    },
    /// `AC`: an area colour fill.
    AreaColour {
        /// Colour token.
        colour: String,
        /// Transparency: 0 opaque, 1 25 %, 2 50 %, 3 75 %.
        transparency: u8,
    },
    /// `AP`: an area pattern.
    AreaPattern {
        /// Pattern name.
        name: String,
        /// Rotation, if any.
        rotation: Option<Rotation>,
    },
    /// `TX`: plain text.
    Text {
        /// What to write.
        text: TextSource,
        /// Placement and look.
        style: TextStyle,
    },
    /// `TE`: formatted text, a C `printf` format over attribute values.
    FormattedText {
        /// Format, for example `by %s`.
        format: String,
        /// Attributes, in format order.
        attributes: Vec<String>,
        /// Placement and look.
        style: TextStyle,
    },
    /// `CS`: a conditional symbology procedure, for example `DEPARE03`.
    Conditional {
        /// Procedure name.
        name: String,
    },
    /// A dashed black line from a point feature along a true bearing for a
    /// distance on the ground: full-length light sector limits (LIGHTS06).
    /// Procedures make it; it has no text form in look-up tables.
    Leg {
        /// True bearing from the feature, degrees.
        bearing_deg: f64,
        /// Length in nautical miles.
        length_nm: f64,
    },
}

/// Why an instruction did not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

/// Splits on `sep` outside single quotes.
fn split_quoted(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        if c == '\'' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            out.push(&s[start..i]);
            start = i + 1;
        }
    }
    out.push(&s[start..]);
    out
}

fn unquote(s: &str) -> Option<&str> {
    s.strip_prefix('\'')?.strip_suffix('\'')
}

fn rotation(p: Option<&&str>) -> Option<Rotation> {
    let p = p?.trim();
    if p.is_empty() {
        None
    } else if let Ok(v) = p.parse() {
        Some(Rotation::Degrees(v))
    } else {
        Some(Rotation::Attribute(p.to_string()))
    }
}

fn num<T: std::str::FromStr>(p: &[&str], i: usize, what: &str) -> Result<T, ParseError> {
    p.get(i)
        .and_then(|s| s.trim().parse().ok())
        .ok_or_else(|| ParseError(format!("{what}: parameter {} is not a number", i + 1)))
}

fn text_style(p: &[&str], first: usize, what: &str) -> Result<TextStyle, ParseError> {
    let get = |i: usize| p.get(first + i).map_or("", |s| s.trim());
    Ok(TextStyle {
        hjust: num(p, first, what)?,
        vjust: num(p, first + 1, what)?,
        space: num(p, first + 2, what)?,
        chars: unquote(get(3)).unwrap_or(get(3)).to_string(),
        x_offset: num(p, first + 4, what)?,
        y_offset: num(p, first + 5, what)?,
        colour: get(6).to_string(),
        group: num(p, first + 7, what)?,
    })
}

impl Instruction {
    /// Parses one command such as `LS(DASH,2,CHMGF)`.
    pub fn parse(cmd: &str) -> Result<Self, ParseError> {
        let cmd = cmd.trim();
        let open = cmd
            .find('(')
            .ok_or_else(|| ParseError(format!("{cmd}: no '('")))?;
        let body = cmd[open + 1..]
            .strip_suffix(')')
            .ok_or_else(|| ParseError(format!("{cmd}: no ')'")))?;
        let p = split_quoted(body, ',');
        let first = || p[0].trim().to_string();
        let what = &cmd[..open];
        Ok(match what {
            "SY" => Self::Symbol {
                name: first(),
                rotation: rotation(p.get(1)),
            },
            "LS" => Self::SimpleLine {
                pattern: match p[0].trim() {
                    "SOLD" => LinePattern::Solid,
                    "DASH" => LinePattern::Dash,
                    "DOTT" => LinePattern::Dot,
                    other => return Err(ParseError(format!("{cmd}: line pattern {other}"))),
                },
                width: num(&p, 1, what)?,
                colour: p.get(2).map_or("", |s| s.trim()).to_string(),
            },
            "LC" => Self::ComplexLine { name: first() },
            "AC" => Self::AreaColour {
                colour: first(),
                transparency: if p.len() > 1 { num(&p, 1, what)? } else { 0 },
            },
            "AP" => Self::AreaPattern {
                name: first(),
                rotation: rotation(p.get(1)),
            },
            "TX" => {
                let t = p[0].trim();
                Self::Text {
                    text: match unquote(t) {
                        Some(lit) => TextSource::Literal(lit.to_string()),
                        None => TextSource::Attribute(t.to_string()),
                    },
                    style: text_style(&p, 1, what)?,
                }
            }
            "TE" => Self::FormattedText {
                format: unquote(p[0].trim()).unwrap_or(p[0].trim()).to_string(),
                attributes: p
                    .get(1)
                    .map(|s| {
                        let s = s.trim();
                        unquote(s)
                            .unwrap_or(s)
                            .split(',')
                            .map(|a| a.trim().to_string())
                            .filter(|a| !a.is_empty())
                            .collect()
                    })
                    .unwrap_or_default(),
                style: text_style(&p, 2, what)?,
            },
            "CS" => Self::Conditional { name: first() },
            other => return Err(ParseError(format!("{cmd}: unknown command {other}"))),
        })
    }

    /// Parses a whole instruction string: commands separated by `;`.
    /// Empty commands are skipped.
    pub fn parse_all(s: &str) -> Result<Vec<Self>, ParseError> {
        split_quoted(s, ';')
            .into_iter()
            .filter(|c| !c.trim().is_empty())
            .map(Self::parse)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        let v = Instruction::parse_all(
            "AC(DEPVS);AP(DIAMOND1);LS(DASH,2,CHGRD);SY(BOYLAT13,ORIENT);CS(DEPARE03)",
        )
        .expect("parses");
        assert_eq!(
            v[0],
            Instruction::AreaColour {
                colour: "DEPVS".into(),
                transparency: 0
            }
        );
        assert_eq!(
            v[2],
            Instruction::SimpleLine {
                pattern: LinePattern::Dash,
                width: 2,
                colour: "CHGRD".into()
            }
        );
        assert_eq!(
            v[3],
            Instruction::Symbol {
                name: "BOYLAT13".into(),
                rotation: Some(Rotation::Attribute("ORIENT".into()))
            }
        );
        assert_eq!(
            v[4],
            Instruction::Conditional {
                name: "DEPARE03".into()
            }
        );
        assert_eq!(
            Instruction::parse("AC(CHBRN,3)").expect("ac"),
            Instruction::AreaColour {
                colour: "CHBRN".into(),
                transparency: 3
            }
        );
    }

    #[test]
    fn parses_text_with_quoted_commas() {
        let tx = Instruction::parse("TX(OBJNAM,1,2,3,'15110',0,-1,CHBLK,26)").expect("tx");
        let Instruction::Text { text, style } = tx else {
            panic!("not text")
        };
        assert_eq!(text, TextSource::Attribute("OBJNAM".into()));
        assert_eq!(
            (
                style.hjust,
                style.chars.as_str(),
                style.y_offset,
                style.group
            ),
            (1, "15110", -1, 26)
        );
        let te =
            Instruction::parse("TE('clr %4.1lf','VERCLR',3,1,2,'15110',1,0,CHBLK,11)").expect("te");
        let Instruction::FormattedText {
            format, attributes, ..
        } = te
        else {
            panic!("not formatted text")
        };
        assert_eq!(
            (format.as_str(), attributes),
            ("clr %4.1lf", vec!["VERCLR".to_string()])
        );
        let two = Instruction::parse("TE('%s, %s','OBJNAM,NOBJNM',3,1,2,'15110',1,0,CHBLK,26)")
            .expect("te");
        assert!(
            matches!(two, Instruction::FormattedText { attributes, .. } if attributes.len() == 2)
        );
        assert!(Instruction::parse("XX(1)").is_err());
        assert!(Instruction::parse("LS(WAVY,1,CHBLK)").is_err());
    }
}
