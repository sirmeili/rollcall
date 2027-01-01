//! Compiles the program again when a migration is added, which nothing in src/ names.

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
