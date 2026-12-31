//! Icon, version and manifest of the program for Windows, from OrcaSlicer.rc.in.
fn main() {
    println!("cargo::rerun-if-changed=windows");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon_with_id("windows/OrcaSlicer.ico", "2")
        .set_manifest_file("windows/OrcaSlicer.manifest")
        .set("CompanyName", "SoftFever")
        .set("FileDescription", "OrcaSlicer")
        .set("ProductName", "OrcaSlicer")
        .set("InternalName", "OrcaSlicer")
        .set("OriginalFilename", "orca-slicer.exe")
        .compile()
        .expect("the resource compiler of the Windows SDK");
}
