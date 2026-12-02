//! A portrayal library: colour tables and look-up tables. Recdis ships an
//! open library of its own ([`Library::builtin`]); the official IHO
//! Presentation Library, when a user owns it, is laid over it.

use std::collections::HashMap;

use serde::Deserialize;

use super::instruction::Instruction;
use super::lookup::{Condition, Entry, LookupTables, Table};
use super::settings::DisplayCategory;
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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColourFile {
    colours: HashMap<String, [String; 3]>,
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
        })
    }

    /// The open library shipped with Recdis.
    pub fn builtin() -> Self {
        Self::from_toml(
            include_str!("../../library/colours.toml"),
            include_str!("../../library/lookup.toml"),
        )
        .unwrap_or_else(|e| panic!("built-in portrayal library: {e}"))
    }

    /// Lays another library over this one: its colours and look-up
    /// entries replace the ones they match, the rest are added.
    pub fn overlay(&mut self, other: Self) {
        for (token, c) in other.colours.colours {
            self.colours.colours.insert(token, c);
        }
        self.lookup.overlay(other.lookup);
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
        // Every colour named by an instruction exists.
        for e in lib.lookup.entries() {
            for i in &e.instructions {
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
