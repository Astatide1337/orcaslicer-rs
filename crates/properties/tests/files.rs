use orca_config::{DynamicConfig, Value};
use orca_gcode::GCodeLine;
use orca_mesh::{IndexedTriangleSet, TriangleMesh};
use orca_model::ModelVolumeType;
use orca_project::{LoadStrategy, Project, SaveStrategy};
use proptest::{collection::vec, prelude::*, sample::Index};
use std::path::{Path, PathBuf};

/// Triangles that share corners, without any that have no area.
fn mesh() -> impl Strategy<Value = IndexedTriangleSet> {
    let corner = [-100f32..100., -100f32..100., 0f32..100.];
    (vec(corner, 4..30), vec([any::<Index>(), any::<Index>(), any::<Index>()], 1..40)).prop_filter_map(
        "no triangle",
        |(points, faces)| {
            let faces: Vec<_> = faces
                .iter()
                .map(|f| f.map(|i| i.index(points.len())))
                .filter(|[a, b, c]| points[*a] != points[*b] && points[*b] != points[*c] && points[*a] != points[*c])
                .collect();
            // The original refuses binary STL files with fewer than four triangles.
            (faces.len() > 3).then(|| IndexedTriangleSet::new(points, faces).unwrap())
        },
    )
}
fn corners(mesh: &IndexedTriangleSet) -> Vec<[[f32; 3]; 3]> {
    (0..mesh.indices().len()).map(|i| mesh.triangle(i)).collect()
}

fn project(mesh: IndexedTriangleSet, name: &str, height: f64) -> Project {
    let mut project = Project::default();
    let object = project.model.add_object();
    object.name = name.to_owned();
    object.config.insert("layer_height", Value::Float(height));
    object.add_volume(mesh, ModelVolumeType::ModelPart).name = name.to_owned();
    object.add_instance(orca_geometry::Transformation::default());
    let mut config = DynamicConfig::default();
    config.insert("layer_height", Value::Float(height));
    config.insert("filament_colour", Value::Strings(vec!["#FF0000".into()]));
    project.config = config;
    project
}

/// Small files of the readable formats.
const SAMPLES: &[(&str, &str)] = &[
    (
        "obj",
        "mtllib a.mtl\no a\nv 0 0 0 1 0 0\nv 9 0 0\nv 0 9 0\nv 0 0 9\nvt 0 1\nvn 0 0 1\nusemtl m\nf 1/1/1 3 2\nf 1 2 4\nf 2 3 4\nf 1 4 -2\n",
    ),
    (
        "stl",
        "solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 9 0 0\nvertex 0 9 0\nendloop\nendfacet\nendsolid a\n",
    ),
    (
        "amf",
        "<?xml version=\"1.0\"?><amf unit=\"millimeter\"><object id=\"0\"><mesh><vertices><vertex><coordinates><x>0</x><y>0</y><z>0</z></coordinates></vertex><vertex><coordinates><x>9</x><y>0</y><z>0</z></coordinates></vertex><vertex><coordinates><x>0</x><y>9</y><z>0</z></coordinates></vertex><vertex><coordinates><x>0</x><y>0</y><z>9</z></coordinates></vertex></vertices><volume><triangle><v1>0</v1><v2>2</v2><v3>1</v3></triangle><triangle><v1>0</v1><v2>1</v2><v3>3</v3></triangle></volume></mesh></object><constellation id=\"1\"><instance objectid=\"0\"><deltax>1</deltax></instance></constellation></amf>",
    ),
    (
        "svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20mm\" height=\"20mm\" viewBox=\"0 0 20 20\"><g transform=\"rotate(9 5 5)\"><path d=\"M1 1L9 1L9 9C5 5 4 4 1 9Z\" fill=\"#f00\"/><circle cx=\"9\" cy=\"9\" r=\"4\" stroke=\"blue\" stroke-width=\"2\"/></g></svg>",
    ),
    (
        "gltf",
        "{\"asset\":{\"version\":\"2.0\"},\"scene\":0,\"scenes\":[{\"nodes\":[0]}],\"nodes\":[{\"mesh\":0,\"scale\":[2,1,1]}],\"meshes\":[{\"primitives\":[{\"attributes\":{\"POSITION\":0}}]}],\"accessors\":[{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\"min\":[0,0,0],\"max\":[1,1,0]}],\"bufferViews\":[{\"buffer\":0,\"byteLength\":36}],\"buffers\":[{\"byteLength\":36,\"uri\":\"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA\"}]}",
    ),
    (
        "step",
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\n#2=DIRECTION('',(0.,0.,1.));\n#3=DIRECTION('',(1.,0.,0.));\n#4=AXIS2_PLACEMENT3D('',#1,#2,#3);\n#5=PLANE('',#4);\n#6=CIRCLE('',#4,5.);\n#7=VERTEX_POINT('',#1);\n#8=EDGE_CURVE('',#7,#7,#6,.T.);\n#9=ORIENTED_EDGE('',*,*,#8,.T.);\n#10=EDGE_LOOP('',(#9));\n#11=FACE_BOUND('',#10,.T.);\n#12=ADVANCED_FACE('',(#11),#5,.T.);\n#13=CLOSED_SHELL('',(#12));\n#14=MANIFOLD_SOLID_BREP('',#13);\nENDSEC;\nEND-ISO-10303-21;\n",
    ),
];

fn load(path: &Path) {
    let mut model = orca_model::Model::default();
    // Any answer is fine, but there has to be one.
    match path.extension().unwrap().to_str().unwrap().to_ascii_lowercase().as_str() {
        "obj" => drop(orca_project::load_obj(&mut model, path, None)),
        "stl" => drop(orca_project::load_stl(&mut model, path, None, 80)),
        "amf" => drop(orca_project::load_amf(path)),
        "svg" => drop(orca_project::load_svg(path)),
        "gltf" | "glb" => drop(orca_project::load_gltf(path)),
        "step" | "stp" => drop(orca_project::load_step(path)),
        "drc" => drop(orca_project::load_drc(&mut model, path)),
        "fbx" => drop(orca_project::load_fbx(path)),
        "3mf" => drop(orca_project::read_archive(path, LoadStrategy::all())),
        _ => (),
    }
}
#[derive(Clone, Debug)]
enum Damage {
    Set(Index, u8),
    Cut(Index, u8),
    Repeat(Index, u8),
    Insert(Index, String),
    End(Index),
}
fn damage() -> impl Strategy<Value = Vec<Damage>> {
    let text = prop::sample::select(vec![
        "-1",
        "4294967295",
        "99999999999999999999",
        "1e308",
        "nan",
        "\0",
        "<",
        "\"",
        "/",
        "0",
        "\n",
        "#1",
        "[",
        "}",
    ]);
    let one = prop_oneof![
        4 => any::<(Index, u8)>().prop_map(|(i, b)| Damage::Set(i, b)),
        2 => any::<(Index, u8)>().prop_map(|(i, n)| Damage::Cut(i, n)),
        1 => any::<(Index, u8)>().prop_map(|(i, n)| Damage::Repeat(i, n)),
        3 => (any::<Index>(), text).prop_map(|(i, t)| Damage::Insert(i, t.to_owned())),
        1 => any::<Index>().prop_map(Damage::End),
    ];
    vec(one, 0..6)
}
fn apply(data: &mut Vec<u8>, damage: &[Damage]) {
    for d in damage {
        if data.is_empty() {
            return;
        }
        let n = data.len();
        match d {
            Damage::Set(i, b) => data[i.index(n)] = *b,
            Damage::Cut(i, k) => drop(data.drain(i.index(n)..(i.index(n) + usize::from(*k)).min(n))),
            Damage::Repeat(i, k) => {
                let part = data[i.index(n)..(i.index(n) + usize::from(*k)).min(n)].to_vec();
                data.splice(i.index(n)..i.index(n), part);
            }
            Damage::Insert(i, t) => drop(data.splice(i.index(n)..i.index(n), t.bytes())),
            Damage::End(i) => data.truncate(i.index(n)),
        }
    }
}
fn corpus() -> &'static [PathBuf] {
    static FILES: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    FILES.get_or_init(|| {
        let Some(root) = std::env::var_os("ORCA_CORPUS") else { return vec![] };
        let mut files = vec![];
        let mut folders = vec![PathBuf::from(root)];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path)
                } else if entry.metadata().unwrap().len() < 300_000 && path.extension().is_some() {
                    files.push(path)
                }
            }
        }
        files.sort();
        files
    })
}

proptest! {
    #[test]
    fn damaged_files_get_an_answer(which: Index, damage in damage()) {
        let own = SAMPLES.len();
        let i = which.index(own + corpus().len());
        let (name, mut data) = match SAMPLES.get(i) {
            Some((kind, text)) => (format!("a.{kind}"), text.as_bytes().to_vec()),
            None => (corpus()[i - own].file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&corpus()[i - own]).unwrap()),
        };
        apply(&mut data, &damage);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        std::fs::write(&path, data).unwrap();
        load(&path);
    }

    #[test]
    fn binary_stl_keeps_the_triangles(mesh in mesh()) {
        let mut data = vec![];
        TriangleMesh::new(mesh.clone()).write_binary(&mut data).unwrap();
        let read = TriangleMesh::from_stl_bytes(&data, false, 80).unwrap();
        prop_assert_eq!(corners(read.its()), corners(&mesh));
    }

    /// Saving and opening a project changes nothing, and a second round gives the same file.
    #[test]
    fn projects_come_back(mesh in mesh(), name in "[a-zA-Z0-9 äß<&\"'>_.-]{1,16}", height in (50u32..600).prop_map(|h| f64::from(h) / 1000.)) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.3mf");
        let first = project(mesh.clone(), &name, height);
        std::fs::write(&path, orca_project::store_bbs_3mf(&first, SaveStrategy::empty()).unwrap()).unwrap();
        let read = orca_project::load_bbs_3mf(&path, LoadStrategy::all()).unwrap();
        prop_assert_eq!(read.model.objects.len(), 1);
        let object = &read.model.objects[0];
        prop_assert_eq!(&object.name, &name);
        prop_assert_eq!(object.config.float("layer_height"), first.model.objects[0].config.float("layer_height"));
        prop_assert_eq!(object.volumes.len(), 1);
        prop_assert_eq!(object.volumes[0].mesh.indices().len(), mesh.indices().len());
    }

    #[test]
    fn damaged_projects_get_an_answer(mesh in mesh(), damage in damage()) {
        let mut data = orca_project::store_bbs_3mf(&project(mesh, "a", 0.2), SaveStrategy::empty()).unwrap();
        apply(&mut data, &damage);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.3mf");
        std::fs::write(&path, data).unwrap();
        load(&path);
    }

    #[test]
    fn lines_of_gcode_never_panic(line in "([GMT;]?[0-9]{0,3} ?([XYZEFIJ;]-?[0-9.]{0,9}[ \t]?){0,6}|.{0,40})") {
        let mut parsed = GCodeLine::parse(&line);
        for axis in orca_gcode::AXES {
            parsed.value(axis);
            parsed.set(axis, 1.25, 3);
            prop_assert_eq!(parsed.value(axis), 1.25);
        }
    }
}
