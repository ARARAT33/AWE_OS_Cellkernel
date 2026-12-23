//! Universal OS Compatibility Runtimes for AWEOS.
//!
//! Provides four OS personality engines plus a cross-runtime bridge:
//!
//! | Module   | Binary format      | Syscall ABI   | IPC              |
//! |----------|--------------------|---------------|------------------|
//! | `linux`  | ELF64              | Linux x86_64  | POSIX            |
//! | `windows`| PE32+ (COFF)       | NT/Win32      | Named pipes, reg |
//! | `macos`  | Mach-O 64-bit      | Darwin/BSD    | Mach ports       |
//! | `android`| DEX / APK          | Linux + ART   | Binder           |
//! | `wlin`   | — (bridge)         | — (bridge)    | shared handles   |

pub mod android;
pub mod linux;
pub mod macos;
pub mod windows;
pub mod wlin;
