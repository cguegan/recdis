//! Applying S-57 update files (`.001`, `.002` …) to a base cell.
//!
//! Updates are applied strictly in sequence. A missing update, an update for
//! another edition, or a record whose version does not follow the one in the
//! cell stops the process with an error: a partly updated chart must never be
//! shown as if it were current (REQ-CHART-002).

use std::fmt;

use crate::s57::{CellFile, RawAttribute, UpdateControl, UpdateInstruction};

/// The attribute value S-57 uses to mean "delete this attribute" in an update.
pub const DELETE_VALUE: &str = "\u{7f}";

/// Why an update could not be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// The update belongs to another cell.
    WrongCell {
        /// Cell name of the base.
        base: String,
        /// Cell name in the update.
        update: String,
    },
    /// The update is for another edition of the cell.
    WrongEdition {
        /// Edition of the base.
        base: u32,
        /// Edition named in the update.
        update: u32,
    },
    /// The update does not follow the last one applied.
    OutOfSequence {
        /// Update number expected next.
        expected: u32,
        /// Update number found.
        found: u32,
    },
    /// The update cancels the cell (edition 0): it must be withdrawn.
    CellCancelled,
    /// The update names a record that is not in the cell.
    MissingTarget {
        /// Record type (100 for features, 110 to 140 for vectors).
        rcnm: u8,
        /// Record identifier.
        rcid: u32,
    },
    /// The update inserts a record that already exists.
    AlreadyExists {
        /// Record type.
        rcnm: u8,
        /// Record identifier.
        rcid: u32,
    },
    /// The record version in the update does not follow the cell's.
    VersionMismatch {
        /// Record type.
        rcnm: u8,
        /// Record identifier.
        rcid: u32,
        /// Version in the cell.
        have: u16,
        /// Version in the update.
        update: u16,
    },
    /// An update control field points outside the list it changes.
    BadControl {
        /// Record type.
        rcnm: u8,
        /// Record identifier.
        rcid: u32,
        /// Control field tag.
        tag: &'static str,
    },
    /// The update instruction code is not insert, delete or modify.
    UnknownInstruction {
        /// Record type.
        rcnm: u8,
        /// Record identifier.
        rcid: u32,
    },
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongCell { base, update } => write!(f, "update {update} is not for cell {base}"),
            Self::WrongEdition { base, update } => {
                write!(f, "update is for edition {update}, cell is edition {base}")
            }
            Self::OutOfSequence { expected, found } => {
                write!(f, "expected update {expected}, found update {found}")
            }
            Self::CellCancelled => f.write_str("the update cancels this cell"),
            Self::MissingTarget { rcnm, rcid } => {
                write!(f, "record {rcnm}/{rcid} is not in the cell")
            }
            Self::AlreadyExists { rcnm, rcid } => write!(f, "record {rcnm}/{rcid} already exists"),
            Self::VersionMismatch {
                rcnm,
                rcid,
                have,
                update,
            } => write!(
                f,
                "record {rcnm}/{rcid} is version {have}, update is version {update}"
            ),
            Self::BadControl { rcnm, rcid, tag } => {
                write!(f, "{tag} of record {rcnm}/{rcid} points outside its list")
            }
            Self::UnknownInstruction { rcnm, rcid } => {
                write!(f, "record {rcnm}/{rcid} has an unknown update instruction")
            }
        }
    }
}

impl std::error::Error for UpdateError {}

const FEATURE_RCNM: u8 = 100;

fn stem(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// Applies a control field to a list: insert, delete or replace `count`
/// entries starting at the 1-based `index`.
fn apply_list<T: Clone>(target: &mut Vec<T>, ctl: UpdateControl, items: &[T]) -> Option<()> {
    let start = ctl.index.checked_sub(1)?;
    let end = start.checked_add(ctl.count)?;
    match ctl.instruction {
        UpdateInstruction::Insert => {
            if start > target.len() || items.len() < ctl.count {
                return None;
            }
            target.splice(start..start, items[..ctl.count].iter().cloned());
        }
        UpdateInstruction::Delete => {
            if end > target.len() {
                return None;
            }
            target.drain(start..end);
        }
        UpdateInstruction::Modify => {
            if end > target.len() || items.len() < ctl.count {
                return None;
            }
            target[start..end].clone_from_slice(&items[..ctl.count]);
        }
        UpdateInstruction::Other(_) => return None,
    }
    Some(())
}

/// Replaces, adds or (with [`DELETE_VALUE`]) removes attributes by code.
fn apply_attributes(target: &mut Vec<RawAttribute>, changes: &[RawAttribute]) {
    for c in changes {
        let pos = target.iter().position(|a| a.code == c.code);
        match (pos, c.value == DELETE_VALUE) {
            (Some(i), true) => {
                target.remove(i);
            }
            (Some(i), false) => target[i].value.clone_from(&c.value),
            (None, true) => {}
            (None, false) => target.push(c.clone()),
        }
    }
}

fn check_version(rcnm: u8, rcid: u32, have: u16, update: u16) -> Result<(), UpdateError> {
    if have.checked_add(1) == Some(update) {
        Ok(())
    } else {
        Err(UpdateError::VersionMismatch {
            rcnm,
            rcid,
            have,
            update,
        })
    }
}

/// Applies one update file to a cell. On error the cell may be partly
/// updated and must be discarded.
pub fn apply(cell: &mut CellFile, update: &CellFile) -> Result<(), UpdateError> {
    let (base, upd) = (&cell.dataset, &update.dataset);
    if stem(&base.name) != stem(&upd.name) {
        return Err(UpdateError::WrongCell {
            base: base.name.clone(),
            update: upd.name.clone(),
        });
    }
    if upd.edition == 0 {
        return Err(UpdateError::CellCancelled);
    }
    if upd.edition != base.edition {
        return Err(UpdateError::WrongEdition {
            base: base.edition,
            update: upd.edition,
        });
    }
    if upd.update != base.update + 1 {
        return Err(UpdateError::OutOfSequence {
            expected: base.update + 1,
            found: upd.update,
        });
    }

    for u in &update.vector_updates {
        let (rcnm, rcid) = (u.key.rcnm, u.key.rcid);
        let bad = |tag| UpdateError::BadControl { rcnm, rcid, tag };
        match u.ruin {
            UpdateInstruction::Insert => {
                if cell.vectors.contains_key(&u.key) {
                    return Err(UpdateError::AlreadyExists { rcnm, rcid });
                }
                let mut v = u.clone();
                v.pointer_control = None;
                v.coord_control = None;
                cell.vectors.insert(u.key, v);
            }
            UpdateInstruction::Delete => {
                let old = cell
                    .vectors
                    .get(&u.key)
                    .ok_or(UpdateError::MissingTarget { rcnm, rcid })?;
                check_version(rcnm, rcid, old.rver, u.rver)?;
                cell.vectors.remove(&u.key);
            }
            UpdateInstruction::Modify => {
                let v = cell
                    .vectors
                    .get_mut(&u.key)
                    .ok_or(UpdateError::MissingTarget { rcnm, rcid })?;
                check_version(rcnm, rcid, v.rver, u.rver)?;
                v.rver = u.rver;
                apply_attributes(&mut v.attributes, &u.attributes);
                if let Some(ctl) = u.pointer_control {
                    apply_list(&mut v.pointers, ctl, &u.pointers).ok_or_else(|| bad("VRPC"))?;
                }
                if let Some(ctl) = u.coord_control {
                    // A delete carries no coordinates, so pick the list by
                    // what the vector already holds (soundings are 3-D).
                    if u.coords_3d.is_empty() && v.coords_3d.is_empty() {
                        apply_list(&mut v.coords_2d, ctl, &u.coords_2d)
                    } else {
                        apply_list(&mut v.coords_3d, ctl, &u.coords_3d)
                    }
                    .ok_or_else(|| bad("SGCC"))?;
                }
            }
            UpdateInstruction::Other(_) => {
                return Err(UpdateError::UnknownInstruction { rcnm, rcid });
            }
        }
    }

    for u in &update.features {
        let (rcnm, rcid) = (FEATURE_RCNM, u.rcid);
        let bad = |tag| UpdateError::BadControl { rcnm, rcid, tag };
        let pos = cell.features.iter().position(|f| f.rcid == u.rcid);
        match u.ruin {
            UpdateInstruction::Insert => {
                if pos.is_some() {
                    return Err(UpdateError::AlreadyExists { rcnm, rcid });
                }
                let mut f = u.clone();
                f.spatial_control = None;
                f.related_control = None;
                cell.features.push(f);
            }
            UpdateInstruction::Delete => {
                let i = pos.ok_or(UpdateError::MissingTarget { rcnm, rcid })?;
                check_version(rcnm, rcid, cell.features[i].rver, u.rver)?;
                cell.features.remove(i);
            }
            UpdateInstruction::Modify => {
                let i = pos.ok_or(UpdateError::MissingTarget { rcnm, rcid })?;
                let f = &mut cell.features[i];
                check_version(rcnm, rcid, f.rver, u.rver)?;
                f.rver = u.rver;
                apply_attributes(&mut f.attributes, &u.attributes);
                apply_attributes(&mut f.national_attributes, &u.national_attributes);
                if let Some(ctl) = u.spatial_control {
                    apply_list(&mut f.spatial, ctl, &u.spatial).ok_or_else(|| bad("FSPC"))?;
                }
                if let Some(ctl) = u.related_control {
                    apply_list(&mut f.related, ctl, &u.related).ok_or_else(|| bad("FFPC"))?;
                }
            }
            UpdateInstruction::Other(_) => {
                return Err(UpdateError::UnknownInstruction { rcnm, rcid });
            }
        }
    }

    cell.dataset.update = upd.update;
    if !upd.update_date.trim().is_empty() {
        cell.dataset.update_date.clone_from(&upd.update_date);
    }
    if !upd.issue_date.trim().is_empty() {
        cell.dataset.issue_date.clone_from(&upd.issue_date);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::s57::DatasetInfo;

    fn ctl(instruction: UpdateInstruction, index: usize, count: usize) -> UpdateControl {
        UpdateControl {
            instruction,
            index,
            count,
        }
    }

    #[test]
    fn list_insert_delete_modify() {
        let mut v = vec![1, 2, 3, 4];
        apply_list(&mut v, ctl(UpdateInstruction::Insert, 2, 2), &[8, 9]).expect("insert");
        assert_eq!(v, [1, 8, 9, 2, 3, 4]);
        apply_list(&mut v, ctl(UpdateInstruction::Delete, 1, 3), &[]).expect("delete");
        assert_eq!(v, [2, 3, 4]);
        apply_list(&mut v, ctl(UpdateInstruction::Modify, 3, 1), &[7]).expect("modify");
        assert_eq!(v, [2, 3, 7]);
        apply_list(&mut v, ctl(UpdateInstruction::Insert, 4, 1), &[5]).expect("append");
        assert_eq!(v, [2, 3, 7, 5]);
    }

    #[test]
    fn list_controls_outside_the_list_are_errors() {
        let mut v = vec![1, 2];
        assert!(apply_list(&mut v, ctl(UpdateInstruction::Delete, 2, 2), &[]).is_none());
        assert!(apply_list(&mut v, ctl(UpdateInstruction::Insert, 4, 1), &[9]).is_none());
        assert!(apply_list(&mut v, ctl(UpdateInstruction::Modify, 0, 1), &[9]).is_none());
        assert!(apply_list(&mut v, ctl(UpdateInstruction::Insert, 1, 2), &[9]).is_none());
        assert_eq!(v, [1, 2]);
    }

    #[test]
    fn attributes_replace_add_and_delete() {
        let a = |code, value: &str| RawAttribute {
            code,
            value: value.into(),
        };
        let mut t = vec![a(1, "x"), a(2, "y")];
        apply_attributes(&mut t, &[a(2, "z"), a(3, "new"), a(1, DELETE_VALUE)]);
        assert_eq!(t, vec![a(2, "z"), a(3, "new")]);
    }

    fn cell(name: &str, edition: u32, update: u32) -> CellFile {
        CellFile {
            dataset: DatasetInfo {
                name: name.into(),
                edition,
                update,
                ..DatasetInfo::default()
            },
            ..CellFile::default()
        }
    }

    #[test]
    fn refuses_gaps_other_editions_and_other_cells() {
        let mut base = cell("US5XX01M.000", 3, 0);
        assert_eq!(
            apply(&mut base, &cell("US5XX01M.002", 3, 2)),
            Err(UpdateError::OutOfSequence {
                expected: 1,
                found: 2
            })
        );
        assert!(matches!(
            apply(&mut base, &cell("US5XX01M.001", 4, 1)),
            Err(UpdateError::WrongEdition { .. })
        ));
        assert!(matches!(
            apply(&mut base, &cell("US5YY02M.001", 3, 1)),
            Err(UpdateError::WrongCell { .. })
        ));
        assert_eq!(
            apply(&mut base, &cell("US5XX01M.001", 0, 1)),
            Err(UpdateError::CellCancelled)
        );
        apply(&mut base, &cell("US5XX01M.001", 3, 1)).expect("in sequence");
        assert_eq!(base.dataset.update, 1);
    }
}
