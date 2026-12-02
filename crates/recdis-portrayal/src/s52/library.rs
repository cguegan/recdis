//! A portrayal library: colour tables and look-up tables. Recdis ships an
//! open library of its own ([`Library::builtin`]); the official IHO
//! Presentation Library, when a user owns it, is laid over it.

use std::collections::HashMap;

use serde::Deserialize;

use super::instruction::Instruction;
use super::lookup::{Condition, Entry, LookupTables, Table};
use super::settings::DisplayCategory;
use super::symbols::Symbol;
use super::vector;
use crate::display::{Palette, Rgba};

/// Colours by token, one per palette.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ColourTables {
    colours: HashMap<String, [Rgba; 3]>,
}

fn index(p: Palette) -> usize {
    match p {
        Palette::Day => 0,
        Palette::Dusk => 1,
        Palette::Night => 2,
    }
}

impl ColourTables {
    /// The colour of a token, `None` for a token the tables lack.
    pub fn get(&self, token: &str, palette: Palette) -> Option<Rgba> {
        self.colours.get(token).map(|c| c[index(palette)])
    }

    /// Sets a token's colour in one palette.
    pub fn set(&mut self, token: &str, palette: Palette, colour: Rgba) {
        let e = self.colours.entry(token.to_string()).or_insert([colour; 3]);
        e[index(palette)] = colour;
    }

    /// Number of tokens.
    pub fn len(&self) -> usize {
        self.colours.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.colours.is_empty()
    }
}

/// Colour and look-up tables together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    /// Colours.
    pub colours: ColourTables,
    /// Look-up tables.
    pub lookup: LookupTables,
    /// Symbols by name.
    pub symbols: HashMap<String, Symbol>,
    /// Area patterns (`AP`) by name.
    pub patterns: HashMap<String, Pattern>,
    /// Complex line styles (`LC`) by name: the simple-line instructions
    /// that draw them.
    pub line_styles: HashMap<String, Vec<Instruction>>,
    /// Symbols repeated along complex lines, by line style name.
    pub line_symbols: HashMap<String, LineSymbol>,
}

/// A symbol repeated along a complex line.
#[derive(Debug, Clone, PartialEq)]
pub struct LineSymbol {
    /// Symbol name.
    pub symbol: String,
    /// Distance between copies, mm on the screen.
    pub spacing_mm: f32,
}

/// An area pattern: hatching or dots in one colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    /// Colour token.
    pub colour: String,
    /// What it draws, at what size.
    pub hatch: crate::display::Hatch,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StyleFile {
    #[serde(default)]
    pattern: HashMap<String, PatternEntry>,
    #[serde(default)]
    line: HashMap<String, LineEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatternEntry {
    kind: String,
    spacing: f32,
    width: f32,
    colour: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LineEntry {
    draw: String,
    symbol: Option<String>,
    spacing: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColourFile {
    colours: HashMap<String, [String; 3]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SymbolFile {
    symbol: HashMap<String, SymbolEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SymbolEntry {
    pivot: [f32; 2],
    colours: String,
    draw: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookupFile {
    entry: Vec<EntryFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryFile {
    class: String,
    table: String,
    #[serde(default)]
    when: Vec<String>,
    priority: u8,
    category: String,
    group: u32,
    #[serde(default = "yes")]
    over_radar: bool,
    draw: String,
}

fn yes() -> bool {
    true
}

fn hex(s: &str) -> Option<Rgba> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    let [_, r, g, b] = v.to_be_bytes();
    Some(Rgba([r, g, b, 0xff]))
}

fn category(s: &str) -> Option<DisplayCategory> {
    Some(match s {
        "base" => DisplayCategory::Base,
        "standard" => DisplayCategory::Standard,
        "other" => DisplayCategory::Other,
        _ => return None,
    })
}

impl Library {
    /// Reads symbols (TOML) into the library.
    pub fn add_symbols(&mut self, symbols: &str) -> Result<(), String> {
        let f: SymbolFile = toml::from_str(symbols).map_err(|e| format!("symbols: {e}"))?;
        for (name, e) in f.symbol {
            let refs =
                vector::colour_refs(&e.colours).map_err(|err| format!("symbol {name}: {err}"))?;
            for token in refs.values() {
                if self.colours.get(token, Palette::Day).is_none() {
                    return Err(format!("symbol {name}: unknown colour {token}"));
                }
            }
            let drawing = vector::draw(&e.draw, &refs, e.pivot)
                .map_err(|err| format!("symbol {name}: {err}"))?;
            self.symbols.insert(name, drawing.into());
        }
        Ok(())
    }

    /// Reads area patterns and complex line styles (TOML).
    pub fn add_styles(&mut self, styles: &str) -> Result<(), String> {
        use crate::display::{Hatch, HatchKind};
        let f: StyleFile = toml::from_str(styles).map_err(|e| format!("styles: {e}"))?;
        for (name, p) in f.pattern {
            let kind = match p.kind.as_str() {
                "diagonal" => HatchKind::Diagonal,
                "cross" => HatchKind::Cross,
                "dots" => HatchKind::Dots,
                other => return Err(format!("pattern {name}: kind {other}")),
            };
            if self.colours.get(&p.colour, Palette::Day).is_none() {
                return Err(format!("pattern {name}: unknown colour {}", p.colour));
            }
            if p.spacing <= p.width || p.width <= 0.0 {
                return Err(format!("pattern {name}: spacing must exceed width"));
            }
            self.patterns.insert(
                name,
                Pattern {
                    colour: p.colour,
                    hatch: Hatch {
                        kind,
                        spacing_mm: p.spacing,
                        width_mm: p.width,
                    },
                },
            );
        }
        for (name, l) in f.line {
            let ins = Instruction::parse_all(&l.draw).map_err(|e| format!("line {name}: {e}"))?;
            if ins
                .iter()
                .any(|i| !matches!(i, Instruction::SimpleLine { .. }))
            {
                return Err(format!("line {name}: only LS instructions"));
            }
            if let Some(symbol) = l.symbol {
                let spacing_mm = l.spacing.unwrap_or(20.0);
                if spacing_mm < 2.0 {
                    return Err(format!("line {name}: spacing below 2 mm"));
                }
                self.line_symbols
                    .insert(name.clone(), LineSymbol { symbol, spacing_mm });
            }
            self.line_styles.insert(name, ins);
        }
        Ok(())
    }

    /// A symbol by name: from the library, or built for buoys and beacons
    /// (`R_` names).
    pub fn symbol(&self, name: &str) -> Option<std::borrow::Cow<'_, Symbol>> {
        if let Some(s) = self.symbols.get(name) {
            return Some(std::borrow::Cow::Borrowed(s));
        }
        super::symbols::generated(name).map(std::borrow::Cow::Owned)
    }

    /// Reads a library from its colour and look-up files (TOML).
    pub fn from_toml(colours: &str, lookup: &str) -> Result<Self, String> {
        let c: ColourFile = toml::from_str(colours).map_err(|e| format!("colours: {e}"))?;
        let mut tables = ColourTables::default();
        for (token, values) in &c.colours {
            for (palette, v) in [Palette::Day, Palette::Dusk, Palette::Night]
                .into_iter()
                .zip(values)
            {
                let rgba = hex(v).ok_or_else(|| format!("colour {token}: {v} is not #rrggbb"))?;
                tables.set(token, palette, rgba);
            }
        }
        let l: LookupFile = toml::from_str(lookup).map_err(|e| format!("lookup: {e}"))?;
        let mut entries = Vec::with_capacity(l.entry.len());
        for (i, e) in l.entry.into_iter().enumerate() {
            let at = || format!("lookup entry {} ({})", i + 1, e.class);
            let instructions =
                Instruction::parse_all(&e.draw).map_err(|err| format!("{}: {err}", at()))?;
            entries.push(Entry {
                table: Table::from_name(&e.table)
                    .ok_or_else(|| format!("{}: table {}", at(), e.table))?,
                conditions: e
                    .when
                    .iter()
                    .map(|w| Condition::parse(w).ok_or_else(|| format!("{}: condition {w}", at())))
                    .collect::<Result<_, _>>()?,
                category: category(&e.category)
                    .ok_or_else(|| format!("{}: category {}", at(), e.category))?,
                priority: e.priority.min(9),
                over_radar: e.over_radar,
                viewing_group: e.group,
                instructions,
                class: e.class,
            });
        }
        Ok(Self {
            colours: tables,
            lookup: LookupTables::new(entries),
            symbols: HashMap::new(),
            patterns: HashMap::new(),
            line_styles: HashMap::new(),
            line_symbols: HashMap::new(),
        })
    }

    /// The open library shipped with Recdis.
    pub fn builtin() -> Self {
        let mut lib = Self::from_toml(
            include_str!("../../library/colours.toml"),
            include_str!("../../library/lookup.toml"),
        )
        .unwrap_or_else(|e| panic!("built-in portrayal library: {e}"));
        lib.add_symbols(include_str!("../../library/symbols.toml"))
            .unwrap_or_else(|e| panic!("built-in symbols: {e}"));
        lib.add_styles(include_str!("../../library/styles.toml"))
            .unwrap_or_else(|e| panic!("built-in styles: {e}"));
        lib
    }

    /// Lays another library over this one. Its colours and symbols
    /// replace the ones of the same name and the rest stay. Its look-up
    /// tables, when it has any, replace these whole, so the two libraries'
    /// rules never mix; symbols it lacks still come from this one.
    pub fn overlay(&mut self, other: Self) {
        for (token, c) in other.colours.colours {
            self.colours.colours.insert(token, c);
        }
        self.symbols.extend(other.symbols);
        self.patterns.extend(other.patterns);
        // A line style the other library defines is its own whole, so
        // Recdis's symbols along it go too.
        for name in other.line_styles.keys() {
            self.line_symbols.remove(name);
        }
        self.line_styles.extend(other.line_styles);
        self.line_symbols.extend(other.line_symbols);
        if !other.lookup.is_empty() {
            self.lookup = other.lookup;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_library_loads() {
        let lib = Library::builtin();
        assert!(lib.colours.len() > 40);
        assert!(lib.lookup.len() > 15);
        assert_eq!(
            lib.colours.get("DEPDW", Palette::Night),
            Some(Rgba([0, 0, 0, 0xff]))
        );
        // Every colour and symbol named by an instruction exists.
        for e in lib.lookup.entries() {
            for i in &e.instructions {
                if let Instruction::Symbol { name, .. } = i {
                    assert!(
                        lib.symbol(name).is_some(),
                        "{} uses unknown symbol {name}",
                        e.class
                    );
                }
                if let Instruction::AreaPattern { name, .. } = i {
                    assert!(
                        lib.patterns.contains_key(name),
                        "{} uses unknown pattern {name}",
                        e.class
                    );
                }
                if let Instruction::ComplexLine { name } = i {
                    assert!(
                        lib.line_styles.contains_key(name),
                        "{} uses unknown line style {name}",
                        e.class
                    );
                    if let Some(s) = lib.line_symbols.get(name) {
                        assert!(
                            lib.symbol(&s.symbol).is_some(),
                            "line style {name} uses unknown symbol {}",
                            s.symbol
                        );
                    }
                }
                let c = match i {
                    Instruction::AreaColour { colour, .. }
                    | Instruction::SimpleLine { colour, .. } => colour,
                    _ => continue,
                };
                assert!(
                    lib.colours.get(c, Palette::Day).is_some(),
                    "{} uses unknown colour {c}",
                    e.class
                );
            }
        }
    }

    #[test]
    fn bad_files_are_refused() {
        assert!(
            Library::from_toml(
                "[colours]\nX = [\"red\", \"#000000\", \"#000000\"]",
                "entry = []"
            )
            .is_err()
        );
        let lookup = "[[entry]]\nclass=\"X\"\ntable=\"NOPE\"\npriority=1\ncategory=\"base\"\ngroup=1\ndraw=\"AC(NODTA)\"";
        let err = Library::from_toml("[colours]", lookup)
            .err()
            .unwrap_or_default();
        assert!(err.contains("table NOPE"), "{err}");
    }
}
