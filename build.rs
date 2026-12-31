#[path = "src/barcode_command.rs"]
mod barcode_command;
#[path = "src/command.rs"]
mod command;
#[path = "src/s3_command.rs"]
mod s3_command;
#[path = "src/serve_command.rs"]
mod serve_command;
use clap_complete::{Shell, generate_to};
fn main() {
    println!("cargo:rerun-if-changed=src/serve_command.rs");
    println!("cargo:rerun-if-changed=src/s3_command.rs");
    println!("cargo:rerun-if-changed=src/barcode_command.rs");
    println!("cargo:rerun-if-changed=src/command.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let dir = std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR");
    for shell in [Shell::Bash, Shell::Zsh, Shell::Fish, Shell::PowerShell] {
        generate_to(shell, &mut command::command(), "itb", &dir).expect("write completion");
    }
}
