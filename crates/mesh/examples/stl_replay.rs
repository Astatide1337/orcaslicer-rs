use orca_mesh::TriangleMesh;
use std::{
    fmt::Write,
    io::{self, BufRead},
    path::PathBuf,
};
fn describe(mesh: &TriangleMesh) -> String {
    let s = mesh.stats();
    let its = mesh.its();
    let mut line = format!(
        "{} {} {:x} {} {} ",
        s.number_of_parts,
        s.open_edges,
        s.volume.to_bits(),
        its.vertices().len(),
        its.indices().len()
    );
    for x in its.vertices().iter().flatten() {
        write!(line, "{:x} ", x.to_bits()).unwrap()
    }
    for i in its.indices().iter().flatten() {
        write!(line, "{i} ").unwrap()
    }
    line.push_str("end");
    line
}
fn main() -> io::Result<()> {
    let out = PathBuf::from(std::env::args_os().nth(1).unwrap());
    let mut n = 0;
    for row in io::stdin().lock().lines() {
        let Ok(mesh) = TriangleMesh::read_stl_file(row?, true) else {
            println!("error");
            continue;
        };
        let mut ascii = Vec::new();
        let mut binary = Vec::new();
        mesh.write_ascii(&mut ascii)?;
        mesh.write_binary(&mut binary)?;
        std::fs::write(out.join(format!("{n}.ascii")), ascii)?;
        std::fs::write(out.join(format!("{n}.bin")), binary)?;
        println!("{}", describe(&mesh));
        n += 1;
    }
    Ok(())
}

#[test]
fn reference_cube() {
    let hex = include_str!("../../../oracle/mesh/0.ascii.hex").trim();
    let ascii: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let binary = include_bytes!("../../../oracle/mesh/0.bin");
    for input in [ascii.as_slice(), binary.as_slice()] {
        let mesh = TriangleMesh::from_stl_bytes(input, true, 80).unwrap();
        assert_eq!(
            describe(&mesh),
            include_str!("../../../oracle/mesh/stl.txt").trim()
        );
        let mut a = Vec::new();
        let mut b = Vec::new();
        mesh.write_ascii(&mut a).unwrap();
        mesh.write_binary(&mut b).unwrap();
        assert_eq!(a, ascii);
        assert_eq!(&b, binary);
    }
}
