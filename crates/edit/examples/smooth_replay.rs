//! Subdivides each STL file named and prints the bits of the vertices and the triangles, as oracle/smooth/main.cpp.
fn main() {
    for path in std::env::args().skip(1) {
        let mesh = orca_mesh::TriangleMesh::read_stl_file(&path, true).expect("readable STL");
        // Said on the error stream: the menu entry is greyed for such meshes.
        eprintln!("open edges: {}", mesh.stats().open_edges);
        let out = orca_edit::smooth::loop_subdivide(mesh.its());
        println!("{} {}", out.vertices().len(), out.indices().len());
        for v in out.vertices() {
            println!("{:08x} {:08x} {:08x}", v[0].to_bits(), v[1].to_bits(), v[2].to_bits());
        }
        for [a, b, c] in out.indices() {
            println!("{a} {b} {c}");
        }
    }
}
