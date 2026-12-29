//! ThreadStandards.cpp, generated with cad-ref --threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Series {
    MetricCoarse,
    MetricFine,
    Unc,
    Unf,
}
#[derive(Debug, Clone, Copy)]
pub struct ThreadSpec {
    pub name: &'static str,
    pub major: f64,
    pub pitch: f64,
    pub series: Series,
}
impl ThreadSpec {
    pub fn depth(self) -> f64 {
        0.6134 * self.pitch
    }
    pub fn minor(self) -> f64 {
        self.major - 1.0825 * self.pitch
    }
    pub fn internal_depth(self) -> f64 {
        0.5 * (self.major - self.minor())
    }
    pub fn imperial(self) -> bool {
        matches!(self.series, Series::Unc | Series::Unf)
    }
}
pub fn threads() -> impl Iterator<Item = ThreadSpec> {
    include_str!("threads.tsv").lines().map(|row| {
        let mut parts = row.split('\t');
        ThreadSpec {
            name: parts.next().unwrap(),
            major: parts.next().unwrap().parse().unwrap(),
            pitch: parts.next().unwrap().parse().unwrap(),
            series: match parts.next().unwrap() {
                "0" => Series::MetricCoarse,
                "1" => Series::MetricFine,
                "2" => Series::Unc,
                "3" => Series::Unf,
                _ => unreachable!(),
            },
        }
    })
}
pub fn find(name: &str) -> Option<ThreadSpec> {
    threads().find(|s| s.name == name)
}

/// CadDocument.cpp kHoleStdTable. Dimensions in millimetres, angles in degrees.
pub fn hole(name: &str, style: i32) -> super::Result<super::Feature> {
    let entries = [
        ("M3", 3.4, 6.5, 3.4, 6.7, 90.0),
        ("M4", 4.5, 8.0, 4.4, 9.0, 90.0),
        ("M5", 5.5, 10.0, 5.4, 11.3, 90.0),
        ("M6", 6.6, 11.0, 6.4, 13.4, 90.0),
        ("M8", 9.0, 15.0, 8.6, 17.9, 90.0),
        ("M10", 11.0, 18.0, 10.6, 22.4, 90.0),
        ("#6-32 UNC", 3.7, 6.4, 3.8, 7.1, 82.0),
        ("#8-32 UNC", 4.5, 7.9, 4.6, 8.4, 82.0),
        ("#10-24 UNC", 5.1, 9.5, 5.3, 9.8, 82.0),
        ("1/4-20 UNC", 6.8, 11.1, 6.9, 12.9, 82.0),
        ("5/16-18 UNC", 8.4, 13.5, 8.6, 16.1, 82.0),
        ("3/8-16 UNC", 10.1, 15.9, 10.2, 19.4, 82.0),
    ];
    let (_, hole_diameter, hole_cbore_diameter, hole_cbore_depth, hole_csink_diameter, hole_csink_angle) = entries
        .into_iter()
        .find(|e| e.0 == name || e.0.strip_suffix(" UNC") == Some(name))
        .ok_or("Unknown hole standard")?;
    Ok(super::Feature {
        kind: super::CadFeatureType::Hole,
        hole_standard: name.into(),
        hole_style: style,
        hole_diameter,
        hole_cbore_diameter,
        hole_cbore_depth,
        hole_csink_diameter,
        hole_csink_angle,
        ..Default::default()
    })
}
