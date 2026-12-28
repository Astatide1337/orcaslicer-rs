fn main() {
    println!("cargo::rustc-check-cfg=cfg(using_z)");
    println!("cargo::rustc-cfg=using_z");
}
