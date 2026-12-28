fn main() {
    let mut c = cc::Build::new();
    c.std("c11").include("src").file("src/parser.c").file("src/scanner.c").warnings(false);
    #[cfg(target_env = "msvc")]
    c.flag("-utf-8");
    println!("cargo:rerun-if-changed=src");
    c.compile("tree-sitter-blood");
}
