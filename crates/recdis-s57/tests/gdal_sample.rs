//! Reads GDAL's S-57 sample cell and checks the result against values that
//! GDAL 3.8 `ogrinfo` reports for the same file (REQ-CHART-001).

use std::collections::BTreeMap;

use recdis_s57::catalogue::Catalogue;
use recdis_s57::s57::{self, FeaturePrimitive, UpdateInstruction, VectorKind};

const SAMPLE: &[u8] = include_bytes!("data/1B5X02NE.000");

fn cell() -> s57::CellFile {
    s57::read_cell(SAMPLE).expect("sample cell reads")
}

#[test]
fn req_chart_001_dataset_matches_gdal() {
    let d = cell().dataset;
    assert_eq!(d.name, "1B5X02NE.000");
    assert_eq!((d.edition, d.update), (1, 0));
    assert_eq!(d.update_date, "19980223");
    assert_eq!(d.intended_usage, 5);
    assert_eq!(d.agency, 65535);
    assert!((d.s57_edition - 3.0).abs() < 1e-9);
    assert_eq!((d.attf_lexical_level, d.natf_lexical_level), (1, 1));
    assert_eq!(d.horizontal_datum, 2);
    assert_eq!((d.vertical_datum, d.sounding_datum), (17, 23));
    assert_eq!(d.compilation_scale, 20000);
    assert_eq!((d.comf, d.somf), (500_000, 10));
}

#[test]
fn req_chart_001_feature_counts_match_gdal() {
    let cell = cell();
    let cat = Catalogue::builtin();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for f in &cell.features {
        let acr = cat
            .class(f.objl)
            .map(|c| c.acronym.clone())
            .unwrap_or_default();
        *counts.entry(acr).or_default() += 1;
        assert_eq!(f.ruin, UpdateInstruction::Insert);
    }
    let expected: BTreeMap<String, usize> = [
        ("COALNE", 1),
        ("DEPARE", 4),
        ("DEPCNT", 4),
        ("LNDARE", 1),
        ("LNDELV", 2),
        ("SBDARE", 2),
        ("SLCONS", 1),
        ("SLOTOP", 1),
        ("SOUNDG", 2),
        ("M_COVR", 1),
        ("M_NSYS", 1),
        ("M_QUAL", 1),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    assert_eq!(counts, expected);
}

#[test]
fn req_chart_001_vector_counts_match_gdal() {
    let cell = cell();
    let count = |k: VectorKind| cell.vectors.keys().filter(|v| v.kind() == k).count();
    assert_eq!(count(VectorKind::IsolatedNode), 3);
    assert_eq!(count(VectorKind::ConnectedNode), 19);
    assert_eq!(count(VectorKind::Edge), 25);
    assert_eq!(count(VectorKind::Face), 0);
}

#[test]
fn req_chart_001_depth_area_matches_gdal() {
    let cell = cell();
    let cat = Catalogue::builtin();
    let f = cell.features.iter().find(|f| f.rcid == 2).expect("RCID 2");
    assert_eq!(f.prim, FeaturePrimitive::Area);
    assert_eq!((f.grup, f.objl, f.rver), (1, 42, 1));
    let name = f.name.expect("base cell features carry FOID");
    assert_eq!(name.to_string(), "FFFF7F4F104502D3");
    assert_eq!((name.fidn, name.fids), (2_135_887_941, 723));
    let attr = |acr: &str| {
        let code = cat.attribute_by_acronym(acr).expect("known attribute").code;
        f.attributes
            .iter()
            .find(|a| a.code == code)
            .map(|a| a.value.clone())
    };
    assert_eq!(attr("DRVAL1").as_deref(), Some("-5"));
    assert_eq!(attr("DRVAL2").as_deref(), Some("0"));
    // Every spatial pointer of the area points at an edge that exists.
    assert!(!f.spatial.is_empty());
    for p in &f.spatial {
        assert_eq!(p.name.kind(), VectorKind::Edge);
        assert!(cell.vectors.contains_key(&p.name));
    }
}

#[test]
fn req_chart_001_soundings_match_gdal() {
    let cell = cell();
    let f = cell
        .features
        .iter()
        .find(|f| f.rcid == 20)
        .expect("RCID 20");
    assert_eq!((f.prim, f.objl), (FeaturePrimitive::Point, 129));
    assert_eq!(f.spatial.len(), 1);
    let node = &cell.vectors[&f.spatial[0].name];
    let got: Vec<(f64, f64, f64)> = node
        .coords_3d
        .iter()
        .map(|&(y, x, z)| {
            let (lat, lon) = cell.to_lat_lon(y, x);
            (lon, lat, cell.to_depth(z))
        })
        .collect();
    // ogrinfo: MULTIPOINT Z ((60.981644 -32.49449 3.4),(60.981344 -32.496424 1.4),
    //                        (60.978142 -32.494874 -3.2),(60.980712 -32.495196 1.2))
    let want = [
        (60.981644, -32.49449, 3.4),
        (60.981344, -32.496424, 1.4),
        (60.978142, -32.494874, -3.2),
        (60.980712, -32.495196, 1.2),
    ];
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g.0 - w.0).abs() < 1e-6 && (g.1 - w.1).abs() < 1e-6 && (g.2 - w.2).abs() < 1e-9,
            "{g:?} vs {w:?}"
        );
    }
}

#[test]
fn req_chart_003_truncated_cell_is_an_error_not_a_panic() {
    for cut in [0, 10, 24, 200, SAMPLE.len() / 2, SAMPLE.len() - 1] {
        assert!(s57::read_cell(&SAMPLE[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn req_chart_003_fuzz_finds_stay_fixed() {
    // Deeply nested format controls once overflowed the stack (found by cargo-fuzz).
    let deep = include_bytes!("data/fuzz/deep-format-nesting.bin");
    assert!(s57::read_cell(deep).is_err());
}

#[test]
fn req_chart_001_geometry_matches_gdal() {
    use recdis_s57::geometry::{Geometry, feature_geometry};
    let cell = cell();
    // Every feature builds.
    for f in &cell.features {
        feature_geometry(&cell, f).expect("geometry builds");
    }
    // DEPARE RCID 2: ogrinfo prints a 27-point ring starting and ending at
    // (60.979426 -32.498666); its shoelace area is 1.501773192558e-05 deg².
    let f = cell.features.iter().find(|f| f.rcid == 2).expect("RCID 2");
    let Ok(Geometry::Area(polys)) = feature_geometry(&cell, f) else {
        panic!("DEPARE 2 is an area");
    };
    assert_eq!(polys.len(), 1);
    let ring = &polys[0].exterior;
    assert_eq!(ring.len(), 27);
    assert_eq!(ring.first(), ring.last());
    assert!(
        ring.iter()
            .any(|p| (p.lon - 60.979426).abs() < 1e-9 && (p.lat + 32.498666).abs() < 1e-9)
    );
    let area: f64 = ring
        .windows(2)
        .map(|w| w[0].lon * w[1].lat - w[1].lon * w[0].lat)
        .sum::<f64>()
        .abs()
        / 2.0;
    assert!((area - 1.501773192558e-5).abs() < 1e-15, "{area}");
    // COALNE RCID 1 is one 15-point line.
    let f = cell.features.iter().find(|f| f.rcid == 1).expect("RCID 1");
    let Ok(Geometry::Lines(lines)) = feature_geometry(&cell, f) else {
        panic!("COALNE 1 is a line");
    };
    assert_eq!(lines.iter().map(Vec::len).collect::<Vec<_>>(), [15]);
}
