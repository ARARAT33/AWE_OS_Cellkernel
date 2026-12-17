//! Assemble the ELF64 user programs from source and expose the
//! resulting binaries to the kernel via `AWE_*_ELF_PATH` env vars
//! (`include_bytes!` in `ring3_cell` and in the `ramfs` table):
//! hello-elf (loader proof), spawn-parent (argv + `Spawn`/`Yield`
//! proof), spawn-child (the image `Spawn` creates), and file-reader
//! (the program `SpawnPath` loads from `/bin/file-reader` to prove
//! ramfs `Open`/`Read`/`Close`). No prebuilt binary is checked in; each ELF
//! is rebuilt from `user/<name>/<src>.S` + `<src>.ld` with GNU
//! binutils (`as`/`ld`, overridable via the `AS`/`LD` environment
//! variables). Missing binutils is a hard build error with an
//! explicit message, never a silently empty image.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(tool: &str, args: &[&std::ffi::OsStr], program: &str) {
    let status = Command::new(tool)
        .args(args)
        .status()
        .unwrap_or_else(|err| {
            panic!(
                "failed to run `{tool}` ({err}); building the {program} user program \
             requires GNU binutils (as/ld) on PATH, or AS/LD set to their paths"
            )
        });
    assert!(
        status.success(),
        "`{tool}` failed with {status} while building the {program} user program"
    );
}

/// Assemble + link one user program and publish its path as
/// `cargo:rustc-env=<env_var>=<elf>`.
fn build_user_program(
    manifest: &Path,
    out_dir: &Path,
    assembler: &str,
    linker: &str,
    dir: &str,
    stem: &str,
    env_var: &str,
) {
    let src_dir = manifest.join("user").join(dir);
    let asm = src_dir.join(format!("{stem}.S"));
    let script = src_dir.join(format!("{stem}.ld"));
    let object = out_dir.join(format!("{dir}.o"));
    let elf = out_dir.join(format!("{dir}.elf"));

    println!("cargo:rerun-if-changed={}", asm.display());
    println!("cargo:rerun-if-changed={}", script.display());

    run(
        assembler,
        &[
            "--64".as_ref(),
            asm.as_os_str(),
            "-o".as_ref(),
            object.as_os_str(),
        ],
        dir,
    );
    run(
        linker,
        &[
            "-m".as_ref(),
            "elf_x86_64".as_ref(),
            "-T".as_ref(),
            script.as_os_str(),
            "-o".as_ref(),
            elf.as_os_str(),
            object.as_os_str(),
        ],
        dir,
    );
    println!("cargo:rustc-env={env_var}={}", elf.display());
}

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));

    println!("cargo:rerun-if-env-changed=AS");
    println!("cargo:rerun-if-env-changed=LD");

    let assembler = env::var("AS").unwrap_or_else(|_| "as".to_string());
    let linker = env::var("LD").unwrap_or_else(|_| "ld".to_string());
    build_user_program(
        &manifest,
        &out_dir,
        &assembler,
        &linker,
        "hello-elf",
        "hello",
        "AWE_HELLO_ELF_PATH",
    );
    build_user_program(
        &manifest,
        &out_dir,
        &assembler,
        &linker,
        "spawn-parent",
        "parent",
        "AWE_SPAWN_PARENT_ELF_PATH",
    );
    build_user_program(
        &manifest,
        &out_dir,
        &assembler,
        &linker,
        "spawn-child",
        "child",
        "AWE_SPAWN_CHILD_ELF_PATH",
    );
    build_user_program(
        &manifest,
        &out_dir,
        &assembler,
        &linker,
        "file-reader",
        "reader",
        "AWE_FILE_READER_ELF_PATH",
    );
    build_user_program(
        &manifest,
        &out_dir,
        &assembler,
        &linker,
        "fs-tool",
        "tool",
        "AWE_FS_TOOL_ELF_PATH",
    );
}
