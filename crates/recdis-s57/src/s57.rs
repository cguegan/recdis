//! S-57 records: dataset description, feature records and vector records.
//!
//! This layer reads one cell file (base cell or update) into plain structs.
//! It does not apply updates or build geometry; those are separate steps.

use std::collections::BTreeMap;
use std::fmt;

use crate::ddf::{self, DdfError, Field, Record, Value};

/// Record name of a vector record: its type (RCNM) and identifier (RCID).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VectorKey {
    /// Record type: 110 isolated node, 120 connected node, 130 edge, 140 face.
    pub rcnm: u8,
    /// Record identifier.
    pub rcid: u32,
}

/// Kind of vector record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorKind {
    /// Isolated node (RCNM 110).
    IsolatedNode,
    /// Connected node (RCNM 120).
    ConnectedNode,
    /// Edge (RCNM 130).
    Edge,
    /// Face (RCNM 140).
    Face,
    /// Any other record type code.
    Other(u8),
}

impl VectorKey {
    /// The kind of vector record this key names.
    pub fn kind(&self) -> VectorKind {
        match self.rcnm {
            110 => VectorKind::IsolatedNode,
            120 => VectorKind::ConnectedNode,
            130 => VectorKind::Edge,
            140 => VectorKind::Face,
            n => VectorKind::Other(n),
        }
    }
}

/// Long name of a feature (LNAM): agency, feature id and subdivision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FeatureName {
    /// Producing agency (AGEN).
    pub agen: u16,
    /// Feature identification number (FIDN).
    pub fidn: u32,
    /// Feature identification subdivision (FIDS).
    pub fids: u16,
}

impl fmt::Display for FeatureName {
    /// Formats like GDAL's LNAM: 16 upper-case hex digits.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04X}{:08X}{:04X}", self.agen, self.fidn, self.fids)
    }
}

/// Record update instruction (RUIN).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateInstruction {
    /// Insert (1). Every record of a base cell uses this.
    Insert,
    /// Delete (2).
    Delete,
    /// Modify (3).
    Modify,
    /// Any other code.
    Other(u8),
}

impl From<u8> for UpdateInstruction {
    fn from(v: u8) -> Self {
        match v {
            1 => Self::Insert,
            2 => Self::Delete,
            3 => Self::Modify,
            n => Self::Other(n),
        }
    }
}

/// Geometric primitive of a feature (PRIM).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeaturePrimitive {
    /// Point (1).
    Point,
    /// Line (2).
    Line,
    /// Area (3).
    Area,
    /// No geometry (255), for example a meta or collection object.
    None,
    /// Any other code.
    Other(u8),
}

impl From<u8> for FeaturePrimitive {
    fn from(v: u8) -> Self {
        match v {
            1 => Self::Point,
            2 => Self::Line,
            3 => Self::Area,
            255 => Self::None,
            n => Self::Other(n),
        }
    }
}

/// Pointer from a feature to a vector record (FSPT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpatialPointer {
    /// Target vector record.
    pub name: VectorKey,
    /// Orientation: 1 forward, 2 reverse, 255 null.
    pub ornt: u8,
    /// Usage: 1 exterior, 2 interior, 3 exterior truncated by the cell edge, 255 null.
    pub usag: u8,
    /// Masking: 1 mask, 2 show, 255 null.
    pub mask: u8,
}

/// Pointer from a feature to another feature (FFPT).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeaturePointer {
    /// Target feature.
    pub lnam: FeatureName,
    /// Relationship indicator: 1 master, 2 slave, 3 peer.
    pub rind: u8,
    /// Comment.
    pub comment: String,
}

/// An attribute code and its value as text, exactly as encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAttribute {
    /// Attribute code (ATTL).
    pub code: u16,
    /// Attribute value (ATVL).
    pub value: String,
}

/// A feature record (FRID and its child fields).
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureRecord {
    /// Record identifier (RCID).
    pub rcid: u32,
    /// Geometric primitive.
    pub prim: FeaturePrimitive,
    /// Group: 1 skin of the earth, 2 other, 255 none.
    pub grup: u8,
    /// Object class code (OBJL).
    pub objl: u16,
    /// Record version (RVER).
    pub rver: u16,
    /// Update instruction.
    pub ruin: UpdateInstruction,
    /// Feature long name (from FOID). Update records that delete or modify a
    /// feature may leave it out; base cell records always carry it.
    pub name: Option<FeatureName>,
    /// Attributes (ATTF).
    pub attributes: Vec<RawAttribute>,
    /// National attributes (NATF).
    pub national_attributes: Vec<RawAttribute>,
    /// Pointers to vector records (FSPT).
    pub spatial: Vec<SpatialPointer>,
    /// Pointers to other features (FFPT).
    pub related: Vec<FeaturePointer>,
    /// Update control for `spatial` (FSPC), in update files only.
    pub spatial_control: Option<UpdateControl>,
    /// Update control for `related` (FFPC), in update files only.
    pub related_control: Option<UpdateControl>,
}

/// Where an update changes a list of pointers or coordinates (FSPC, FFPC,
/// VRPC, SGCC): what to do, from which position, and how many entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateControl {
    /// Insert, delete or modify.
    pub instruction: UpdateInstruction,
    /// Position of the first entry, counted from 1.
    pub index: usize,
    /// Number of entries.
    pub count: usize,
}

/// Pointer from a vector record to another vector record (VRPT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VectorPointer {
    /// Target vector record.
    pub name: VectorKey,
    /// Orientation.
    pub ornt: u8,
    /// Usage.
    pub usag: u8,
    /// Topology indicator: 1 beginning node, 2 end node, 3 left face, 4 right face, 5 containing face.
    pub topi: u8,
    /// Masking.
    pub mask: u8,
}

/// A vector record (VRID and its child fields). Coordinates are raw integers.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorRecord {
    /// Record name.
    pub key: VectorKey,
    /// Record version.
    pub rver: u16,
    /// Update instruction.
    pub ruin: UpdateInstruction,
    /// Attributes (ATTV).
    pub attributes: Vec<RawAttribute>,
    /// Pointers to other vector records (VRPT).
    pub pointers: Vec<VectorPointer>,
    /// 2-D coordinates as (YCOO, XCOO), to be divided by COMF.
    pub coords_2d: Vec<(i32, i32)>,
    /// 3-D coordinates as (YCOO, XCOO, VE3D), divided by COMF and SOMF.
    pub coords_3d: Vec<(i32, i32, i32)>,
    /// Update control for `pointers` (VRPC), in update files only.
    pub pointer_control: Option<UpdateControl>,
    /// Update control for the coordinates (SGCC), in update files only.
    pub coord_control: Option<UpdateControl>,
}

/// Dataset identification and parameters (DSID, DSSI, DSPM).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DatasetInfo {
    /// Dataset name (DSNM), for example `US5MA22M.000`.
    pub name: String,
    /// Edition number (EDTN).
    pub edition: u32,
    /// Update number (UPDN), 0 for a base cell. A re-issue is a base cell
    /// with the number of the last update it includes.
    pub update: u32,
    /// Exchange purpose (EXPP): 1 for a new data set (a base cell, new
    /// edition or re-issue), 2 for a revision (an update file). 0 when the
    /// field is missing.
    pub exchange_purpose: u8,
    /// Update application date (UADT), `YYYYMMDD`.
    pub update_date: String,
    /// Issue date (ISDT), `YYYYMMDD`.
    pub issue_date: String,
    /// Intended usage, the navigational purpose 1 to 6 (INTU).
    pub intended_usage: u8,
    /// Producing agency (AGEN).
    pub agency: u16,
    /// Edition of S-57 (STED).
    pub s57_edition: f64,
    /// ATTF lexical level (AALL).
    pub attf_lexical_level: u8,
    /// NATF lexical level (NALL).
    pub natf_lexical_level: u8,
    /// Horizontal datum code (HDAT); 2 is WGS 84.
    pub horizontal_datum: u8,
    /// Vertical datum code (VDAT).
    pub vertical_datum: u8,
    /// Sounding datum code (SDAT).
    pub sounding_datum: u8,
    /// Compilation scale (CSCL).
    pub compilation_scale: u32,
    /// Coordinate multiplication factor (COMF). 0 in update files, which
    /// use the factor of their base cell.
    pub comf: u32,
    /// 3-D (sounding) multiplication factor (SOMF).
    pub somf: u32,
}

impl DatasetInfo {
    /// Whether this is an update file (EXPP 2), not a base cell. A re-issue
    /// is a base cell although its update number is above 0. Without EXPP
    /// the update number decides.
    pub fn is_update(&self) -> bool {
        match self.exchange_purpose {
            2 => true,
            1 => false,
            _ => self.update > 0,
        }
    }
}

/// One S-57 file: dataset description, features and vectors.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CellFile {
    /// Dataset identification and parameters.
    pub dataset: DatasetInfo,
    /// Feature records in file order.
    pub features: Vec<FeatureRecord>,
    /// Vector records by name (base cells: every vector of the cell).
    pub vectors: BTreeMap<VectorKey, VectorRecord>,
    /// Vector update records in file order (update files only). An update
    /// may name the same vector more than once, so they are kept as a list.
    pub vector_updates: Vec<VectorRecord>,
}

impl CellFile {
    /// Converts a raw 2-D coordinate to (latitude, longitude) in degrees.
    pub fn to_lat_lon(&self, y: i32, x: i32) -> (f64, f64) {
        let comf = f64::from(self.dataset.comf.max(1));
        (f64::from(y) / comf, f64::from(x) / comf)
    }

    /// Converts a raw sounding value to metres.
    pub fn to_depth(&self, z: i32) -> f64 {
        f64::from(z) / f64::from(self.dataset.somf.max(1))
    }
}

/// Why an S-57 file could not be read.
#[derive(Debug, Clone, PartialEq)]
pub enum S57Error {
    /// The ISO 8211 layer failed.
    Ddf(DdfError),
    /// The first data record is not a DSID record.
    NoDatasetRecord,
    /// A record lacks a field or subfield S-57 requires.
    Missing {
        /// Field tag.
        tag: &'static str,
        /// Subfield label, empty when the whole field is missing.
        label: &'static str,
    },
    /// A subfield has a value outside its range.
    OutOfRange {
        /// Field tag.
        tag: &'static str,
        /// Subfield label.
        label: &'static str,
    },
    /// Two vector records share the same name.
    DuplicateVector(VectorKey),
}

impl fmt::Display for S57Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ddf(e) => write!(f, "{e}"),
            Self::NoDatasetRecord => f.write_str("first record is not a DSID record"),
            Self::Missing { tag, label: "" } => write!(f, "missing field {tag}"),
            Self::Missing { tag, label } => write!(f, "missing subfield {tag}.{label}"),
            Self::OutOfRange { tag, label } => write!(f, "value out of range in {tag}.{label}"),
            Self::DuplicateVector(k) => write!(f, "duplicate vector record {}/{}", k.rcnm, k.rcid),
        }
    }
}

impl std::error::Error for S57Error {}

impl From<DdfError> for S57Error {
    fn from(e: DdfError) -> Self {
        Self::Ddf(e)
    }
}

fn int(field: &Field, tag: &'static str, label: &'static str) -> Result<i64, S57Error> {
    field
        .get(label)
        .and_then(Value::as_int)
        .ok_or(S57Error::Missing { tag, label })
}

fn opt_int(field: &Field, label: &str) -> Option<i64> {
    field.get(label).and_then(Value::as_int)
}

fn uint<T: TryFrom<i64>>(
    field: &Field,
    tag: &'static str,
    label: &'static str,
) -> Result<T, S57Error> {
    T::try_from(int(field, tag, label)?).map_err(|_| S57Error::OutOfRange { tag, label })
}

fn opt_uint<T: TryFrom<i64> + Default>(field: &Field, label: &str) -> T {
    opt_int(field, label)
        .and_then(|v| T::try_from(v).ok())
        .unwrap_or_default()
}

fn text(field: &Field, label: &str) -> String {
    field
        .get(label)
        .map(|v| match v {
            Value::Text(t) => t.clone(),
            Value::Int(i) => i.to_string(),
            Value::Real(r) => r.to_string(),
            _ => String::new(),
        })
        .unwrap_or_default()
}

fn group_int(
    field: &Field,
    group: &[Value],
    tag: &'static str,
    label: &'static str,
) -> Result<i64, S57Error> {
    field
        .group_get(group, label)
        .and_then(Value::as_int)
        .ok_or(S57Error::Missing { tag, label })
}

fn group_u8(
    field: &Field,
    group: &[Value],
    tag: &'static str,
    label: &'static str,
) -> Result<u8, S57Error> {
    u8::try_from(group_int(field, group, tag, label)?)
        .map_err(|_| S57Error::OutOfRange { tag, label })
}

fn vector_name(field: &Field, group: &[Value], tag: &'static str) -> Result<VectorKey, S57Error> {
    let b = field
        .group_get(group, "NAME")
        .and_then(Value::as_bytes)
        .ok_or(S57Error::Missing { tag, label: "NAME" })?;
    match b {
        [rcnm, a, b2, c, d] => Ok(VectorKey {
            rcnm: *rcnm,
            rcid: u32::from_le_bytes([*a, *b2, *c, *d]),
        }),
        _ => Err(S57Error::OutOfRange { tag, label: "NAME" }),
    }
}

fn attributes(field: Option<&Field>, tag: &'static str) -> Result<Vec<RawAttribute>, S57Error> {
    let Some(f) = field else {
        return Ok(Vec::new());
    };
    f.groups
        .iter()
        .map(|g| {
            let code = u16::try_from(group_int(f, g, tag, "ATTL")?)
                .map_err(|_| S57Error::OutOfRange { tag, label: "ATTL" })?;
            let value = f
                .group_get(g, "ATVL")
                .and_then(Value::as_text)
                .unwrap_or_default()
                .to_string();
            Ok(RawAttribute { code, value })
        })
        .collect()
}

fn read_dataset(rec: &Record) -> Result<DatasetInfo, S57Error> {
    let dsid = rec.field("DSID").ok_or(S57Error::NoDatasetRecord)?;
    let mut info = DatasetInfo {
        name: text(dsid, "DSNM"),
        edition: text(dsid, "EDTN").trim().parse().unwrap_or(0),
        update: text(dsid, "UPDN").trim().parse().unwrap_or(0),
        exchange_purpose: opt_uint(dsid, "EXPP"),
        update_date: text(dsid, "UADT"),
        issue_date: text(dsid, "ISDT"),
        intended_usage: opt_uint(dsid, "INTU"),
        agency: opt_uint(dsid, "AGEN"),
        s57_edition: dsid.get("STED").and_then(Value::as_real).unwrap_or(0.0),
        ..DatasetInfo::default()
    };
    if let Some(dssi) = rec.field("DSSI") {
        info.attf_lexical_level = opt_uint(dssi, "AALL");
        info.natf_lexical_level = opt_uint(dssi, "NALL");
    }
    Ok(info)
}

fn read_dspm(field: &Field, info: &mut DatasetInfo) -> Result<(), S57Error> {
    info.horizontal_datum = opt_uint(field, "HDAT");
    info.vertical_datum = opt_uint(field, "VDAT");
    info.sounding_datum = opt_uint(field, "SDAT");
    info.compilation_scale = opt_uint(field, "CSCL");
    info.comf = uint(field, "DSPM", "COMF")?;
    info.somf = uint(field, "DSPM", "SOMF")?;
    if info.comf == 0 {
        return Err(S57Error::OutOfRange {
            tag: "DSPM",
            label: "COMF",
        });
    }
    Ok(())
}

fn read_feature(rec: &Record, frid: &Field) -> Result<FeatureRecord, S57Error> {
    let name = match rec.field("FOID") {
        Some(foid) => Some(FeatureName {
            agen: uint(foid, "FOID", "AGEN")?,
            fidn: uint(foid, "FOID", "FIDN")?,
            fids: uint(foid, "FOID", "FIDS")?,
        }),
        None => None,
    };
    let ruin = UpdateInstruction::from(uint::<u8>(frid, "FRID", "RUIN")?);
    if name.is_none() && ruin == UpdateInstruction::Insert {
        return Err(S57Error::Missing {
            tag: "FOID",
            label: "",
        });
    }
    let mut spatial = Vec::new();
    for f in rec.fields_with("FSPT") {
        for g in &f.groups {
            spatial.push(SpatialPointer {
                name: vector_name(f, g, "FSPT")?,
                ornt: group_u8(f, g, "FSPT", "ORNT")?,
                usag: group_u8(f, g, "FSPT", "USAG")?,
                mask: group_u8(f, g, "FSPT", "MASK")?,
            });
        }
    }
    let mut related = Vec::new();
    for f in rec.fields_with("FFPT") {
        for g in &f.groups {
            let b = f
                .group_get(g, "LNAM")
                .and_then(Value::as_bytes)
                .ok_or(S57Error::Missing {
                    tag: "FFPT",
                    label: "LNAM",
                })?;
            let lnam = match b {
                [a0, a1, f0, f1, f2, f3, s0, s1] => FeatureName {
                    agen: u16::from_le_bytes([*a0, *a1]),
                    fidn: u32::from_le_bytes([*f0, *f1, *f2, *f3]),
                    fids: u16::from_le_bytes([*s0, *s1]),
                },
                _ => {
                    return Err(S57Error::OutOfRange {
                        tag: "FFPT",
                        label: "LNAM",
                    });
                }
            };
            related.push(FeaturePointer {
                lnam,
                rind: group_u8(f, g, "FFPT", "RIND")?,
                comment: f
                    .group_get(g, "COMT")
                    .and_then(Value::as_text)
                    .unwrap_or_default()
                    .to_string(),
            });
        }
    }
    Ok(FeatureRecord {
        rcid: uint(frid, "FRID", "RCID")?,
        prim: FeaturePrimitive::from(uint::<u8>(frid, "FRID", "PRIM")?),
        grup: uint(frid, "FRID", "GRUP")?,
        objl: uint(frid, "FRID", "OBJL")?,
        rver: uint(frid, "FRID", "RVER")?,
        ruin,
        name,
        attributes: attributes(rec.field("ATTF"), "ATTF")?,
        national_attributes: attributes(rec.field("NATF"), "NATF")?,
        spatial,
        related,
        spatial_control: control(rec, "FSPC", ["FSUI", "FSIX", "NSPT"])?,
        related_control: control(rec, "FFPC", ["FFUI", "FFIX", "NFPT"])?,
    })
}

fn control(
    rec: &Record,
    tag: &'static str,
    labels: [&'static str; 3],
) -> Result<Option<UpdateControl>, S57Error> {
    let Some(f) = rec.field(tag) else {
        return Ok(None);
    };
    let [ui, ix, n] = labels;
    Ok(Some(UpdateControl {
        instruction: UpdateInstruction::from(uint::<u8>(f, tag, ui)?),
        index: uint(f, tag, ix)?,
        count: uint(f, tag, n)?,
    }))
}

fn coord(v: i64, tag: &'static str, label: &'static str) -> Result<i32, S57Error> {
    i32::try_from(v).map_err(|_| S57Error::OutOfRange { tag, label })
}

fn read_vector(rec: &Record, vrid: &Field) -> Result<VectorRecord, S57Error> {
    let key = VectorKey {
        rcnm: uint(vrid, "VRID", "RCNM")?,
        rcid: uint(vrid, "VRID", "RCID")?,
    };
    let mut pointers = Vec::new();
    for f in rec.fields_with("VRPT") {
        for g in &f.groups {
            pointers.push(VectorPointer {
                name: vector_name(f, g, "VRPT")?,
                ornt: group_u8(f, g, "VRPT", "ORNT")?,
                usag: group_u8(f, g, "VRPT", "USAG")?,
                topi: group_u8(f, g, "VRPT", "TOPI")?,
                mask: group_u8(f, g, "VRPT", "MASK")?,
            });
        }
    }
    let mut coords_2d = Vec::new();
    for f in rec.fields_with("SG2D") {
        for g in &f.groups {
            coords_2d.push((
                coord(group_int(f, g, "SG2D", "YCOO")?, "SG2D", "YCOO")?,
                coord(group_int(f, g, "SG2D", "XCOO")?, "SG2D", "XCOO")?,
            ));
        }
    }
    let mut coords_3d = Vec::new();
    for f in rec.fields_with("SG3D") {
        for g in &f.groups {
            coords_3d.push((
                coord(group_int(f, g, "SG3D", "YCOO")?, "SG3D", "YCOO")?,
                coord(group_int(f, g, "SG3D", "XCOO")?, "SG3D", "XCOO")?,
                coord(group_int(f, g, "SG3D", "VE3D")?, "SG3D", "VE3D")?,
            ));
        }
    }
    Ok(VectorRecord {
        key,
        rver: uint(vrid, "VRID", "RVER")?,
        ruin: UpdateInstruction::from(uint::<u8>(vrid, "VRID", "RUIN")?),
        attributes: attributes(rec.field("ATTV"), "ATTV")?,
        pointers,
        coords_2d,
        coords_3d,
        pointer_control: control(rec, "VRPC", ["VPUI", "VPIX", "NVPT"])?,
        coord_control: control(rec, "SGCC", ["CCUI", "CCIX", "CCNC"])?,
    })
}

/// Reads one S-57 file (a base cell `.000` or an update `.001` and later).
///
/// The bytes must already be plain ISO 8211: decryption happens before this,
/// in `recdis-protection`.
pub fn read_cell(bytes: &[u8]) -> Result<CellFile, S57Error> {
    let mut reader = ddf::Reader::new(bytes)?;
    let first = reader.next_record()?.ok_or(S57Error::NoDatasetRecord)?;
    let mut dataset = read_dataset(&first)?;
    // The lexical level of ATTF and NATF text is set by DSSI, not by the DDR.
    reader.set_lexical_level("ATTF", dataset.attf_lexical_level);
    reader.set_lexical_level("NATF", dataset.natf_lexical_level);
    if let Some(dspm) = first.field("DSPM") {
        read_dspm(dspm, &mut dataset)?;
    }
    let mut cell = CellFile {
        dataset,
        ..CellFile::default()
    };
    while let Some(rec) = reader.next_record()? {
        if let Some(dspm) = rec.field("DSPM") {
            read_dspm(dspm, &mut cell.dataset)?;
        } else if let Some(frid) = rec.field("FRID") {
            cell.features.push(read_feature(&rec, frid)?);
        } else if let Some(vrid) = rec.field("VRID") {
            let v = read_vector(&rec, vrid)?;
            if cell.dataset.is_update() {
                cell.vector_updates.push(v);
            } else if let Some(old) = cell.vectors.insert(v.key, v) {
                return Err(S57Error::DuplicateVector(old.key));
            }
        }
        // Other records (for example catalogue CATD) are not part of a cell.
    }
    // Update files carry no DSPM; they use the COMF and SOMF of their base cell.
    if cell.dataset.comf == 0 && !cell.dataset.is_update() {
        return Err(S57Error::Missing {
            tag: "DSPM",
            label: "",
        });
    }
    Ok(cell)
}

#[cfg(test)]
mod dataset_tests {
    use super::DatasetInfo;

    #[test]
    fn a_reissue_is_a_base_cell() {
        let info = |exchange_purpose, update| DatasetInfo {
            exchange_purpose,
            update,
            ..DatasetInfo::default()
        };
        // A re-issue: EXPP 1 (new) with the number of its last update.
        assert!(!info(1, 3).is_update());
        assert!(info(2, 3).is_update());
        assert!(!info(1, 0).is_update());
        // Without EXPP the update number decides.
        assert!(info(0, 1).is_update());
    }
}
