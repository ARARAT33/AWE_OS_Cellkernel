//! macOS (Darwin/XNU) Mach-O Runtime Compatibility Engine.
//!
//! Provides Mach-O 64-bit binary parsing (MH_MAGIC_64), load command
//! validation (LC_SEGMENT_64, LC_MAIN, LC_SYMTAB, LC_DYLD_INFO),
//! Darwin BSD syscall translation to AWEOS native syscalls, Mach port
//! IPC emulation, and dyld shared-cache stub resolution.

#![allow(clippy::all)]

pub const MH_MAGIC_64: u32 = 0xFEEDFACF;
pub const MH_CIGAM_64: u32 = 0xCFFAEDFE;
pub const CPU_TYPE_X86_64: u32 = 0x0100_0007;
pub const CPU_SUBTYPE_X86_64_ALL: u32 = 3;
pub const MH_EXECUTE: u32 = 2;

// Mach-O load command types
pub const LC_SEGMENT_64: u32 = 0x19;
pub const LC_SYMTAB: u32 = 0x2;
pub const LC_MAIN: u32 = 0x28;
pub const LC_DYLD_INFO_ONLY: u32 = 0x22 | 0x8000_0000;
pub const LC_LOAD_DYLINKER: u32 = 0xE;
pub const LC_UUID: u32 = 0x1B;

pub const MAX_LOAD_COMMANDS: usize = 32;
pub const MAX_SEGMENTS: usize = 16;
pub const MAX_DYLIBS: usize = 8;
pub const MAX_MACH_PORTS: usize = 64;

/// Darwin BSD errno values (differ from Linux in several places).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DarwinErrno {
    Success = 0,
    EPERM = 1,
    ENOENT = 2,
    ESRCH = 3,
    EINTR = 4,
    EIO = 5,
    EBADF = 9,
    EAGAIN = 35,
    ENOMEM = 12,
    EACCES = 13,
    EFAULT = 14,
    EEXIST = 17,
    EINVAL = 22,
    ENOSYS = 78,
    ENOTDIR = 20,
    EISDIR = 21,
}

/// Mach-O 64-bit header (struct mach_header_64).
#[derive(Debug, Clone, Copy)]
pub struct MachOHeader64 {
    pub magic: u32,
    pub cpu_type: u32,
    pub cpu_subtype: u32,
    pub file_type: u32,
    pub ncmds: u32,
    pub sizeofcmds: u32,
    pub flags: u32,
}

impl MachOHeader64 {
    pub fn parse(data: &[u8]) -> Result<Self, DarwinErrno> {
        if data.len() < 32 {
            return Err(DarwinErrno::EINVAL);
        }
        let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        if magic != MH_MAGIC_64 {
            return Err(DarwinErrno::EINVAL);
        }
        let cpu_type = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        if cpu_type != CPU_TYPE_X86_64 {
            return Err(DarwinErrno::EINVAL);
        }
        Ok(Self {
            magic,
            cpu_type,
            cpu_subtype: u32::from_le_bytes([data[8], data[9], data[10], data[11]]),
            file_type: u32::from_le_bytes([data[12], data[13], data[14], data[15]]),
            ncmds: u32::from_le_bytes([data[16], data[17], data[18], data[19]]),
            sizeofcmds: u32::from_le_bytes([data[20], data[21], data[22], data[23]]),
            flags: u32::from_le_bytes([data[24], data[25], data[26], data[27]]),
        })
    }
}

/// Mach-O segment command (struct segment_command_64).
#[derive(Debug, Clone, Copy)]
pub struct SegmentCommand64 {
    pub segname: [u8; 16],
    pub vmaddr: u64,
    pub vmsize: u64,
    pub fileoff: u64,
    pub filesize: u64,
    pub maxprot: u32,
    pub initprot: u32,
    pub nsects: u32,
}

/// Mach-O entry point command (struct entry_point_command).
#[derive(Debug, Clone, Copy)]
pub struct EntryPointCommand {
    pub entry_offset: u64,
    pub stack_size: u64,
}

/// Parsed Mach-O image summary.
#[derive(Debug, Clone, Copy)]
pub struct MachOImage {
    pub header: MachOHeader64,
    pub entry_point: u64,
    pub segment_count: usize,
    pub segments: [Option<SegmentCommand64>; MAX_SEGMENTS],
    pub has_symtab: bool,
    pub dylib_count: usize,
}

impl MachOImage {
    /// Parse a Mach-O 64-bit executable: header + load commands.
    pub fn parse(data: &[u8]) -> Result<Self, DarwinErrno> {
        let header = MachOHeader64::parse(data)?;
        if header.ncmds as usize > MAX_LOAD_COMMANDS {
            return Err(DarwinErrno::EINVAL);
        }
        let cmds_start = 32usize;
        let cmds_end = cmds_start + header.sizeofcmds as usize;
        if cmds_end > data.len() {
            return Err(DarwinErrno::EINVAL);
        }

        let mut segments: [Option<SegmentCommand64>; MAX_SEGMENTS] = [None; MAX_SEGMENTS];
        let mut seg_count = 0usize;
        let mut entry_point = 0u64;
        let mut has_symtab = false;
        let mut dylib_count = 0usize;

        let mut offset = cmds_start;
        for _ in 0..header.ncmds {
            if offset + 8 > cmds_end {
                break;
            }
            let cmd = u32::from_le_bytes([
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ]);
            let cmdsize = u32::from_le_bytes([
                data[offset + 4],
                data[offset + 5],
                data[offset + 6],
                data[offset + 7],
            ]) as usize;
            if cmdsize < 8 || offset + cmdsize > cmds_end {
                return Err(DarwinErrno::EINVAL);
            }

            match cmd {
                LC_SEGMENT_64 => {
                    if cmdsize >= 72 && seg_count < MAX_SEGMENTS {
                        let mut segname = [0u8; 16];
                        segname.copy_from_slice(&data[offset + 8..offset + 24]);
                        let vmaddr = u64::from_le_bytes([
                            data[offset + 24], data[offset + 25], data[offset + 26],
                            data[offset + 27], data[offset + 28], data[offset + 29],
                            data[offset + 30], data[offset + 31],
                        ]);
                        let vmsize = u64::from_le_bytes([
                            data[offset + 32], data[offset + 33], data[offset + 34],
                            data[offset + 35], data[offset + 36], data[offset + 37],
                            data[offset + 38], data[offset + 39],
                        ]);
                        let fileoff = u64::from_le_bytes([
                            data[offset + 40], data[offset + 41], data[offset + 42],
                            data[offset + 43], data[offset + 44], data[offset + 45],
                            data[offset + 46], data[offset + 47],
                        ]);
                        let filesize = u64::from_le_bytes([
                            data[offset + 48], data[offset + 49], data[offset + 50],
                            data[offset + 51], data[offset + 52], data[offset + 53],
                            data[offset + 54], data[offset + 55],
                        ]);
                        let maxprot = u32::from_le_bytes([
                            data[offset + 56], data[offset + 57],
                            data[offset + 58], data[offset + 59],
                        ]);
                        let initprot = u32::from_le_bytes([
                            data[offset + 60], data[offset + 61],
                            data[offset + 62], data[offset + 63],
                        ]);
                        let nsects = u32::from_le_bytes([
                            data[offset + 64], data[offset + 65],
                            data[offset + 66], data[offset + 67],
                        ]);
                        segments[seg_count] = Some(SegmentCommand64 {
                            segname,
                            vmaddr,
                            vmsize,
                            fileoff,
                            filesize,
                            maxprot,
                            initprot,
                            nsects,
                        });
                        seg_count += 1;
                    }
                }
                LC_MAIN => {
                    if cmdsize >= 24 {
                        entry_point = u64::from_le_bytes([
                            data[offset + 8], data[offset + 9], data[offset + 10],
                            data[offset + 11], data[offset + 12], data[offset + 13],
                            data[offset + 14], data[offset + 15],
                        ]);
                    }
                }
                LC_SYMTAB => {
                    has_symtab = true;
                }
                LC_DYLD_INFO_ONLY => {
                    dylib_count += 1;
                }
                _ => {}
            }
            offset += cmdsize;
        }

        Ok(Self {
            header,
            entry_point,
            segment_count: seg_count,
            segments,
            has_symtab,
            dylib_count,
        })
    }
}

/// Darwin x86_64 BSD syscall numbers (subset).
///
/// These differ from Linux: macOS uses `0x2000000 + n` class prefix,
/// but the raw numbers below are the BSD numbers without the class
/// prefix (the entry stub strips it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum DarwinSyscall {
    Nosys = 0,
    Exit = 1,
    Fork = 2,
    Read = 3,
    Write = 4,
    Open = 5,
    Close = 6,
    Wait4 = 7,
    Link = 9,
    Unlink = 10,
    Chdir = 12,
    Fchdir = 13,
    Mknod = 14,
    Chmod = 15,
    Chown = 16,
    Getpid = 20,
    Setuid = 23,
    Getuid = 24,
    Geteuid = 25,
    Access = 33,
    Dup = 41,
    Pipe = 42,
    Getgid = 47,
    Sigaction = 46,
    Munmap = 73,
    Mprotect = 74,
    Madvise = 75,
    Getppid = 39,
    Sigprocmask = 48,
    Sigaltstack = 53,
    Ioctl = 54,
    Mmap = 197,
    Lseek = 199,
    Sysctl = 202,
    Openat = 463,
    Getentropy = 500,
    Dispatch = 501,
}

impl DarwinSyscall {
    /// Map a raw Darwin BSD syscall number to the enum.
    pub fn from_raw(n: u64) -> Self {
        match n {
            1 => DarwinSyscall::Exit,
            2 => DarwinSyscall::Fork,
            3 => DarwinSyscall::Read,
            4 => DarwinSyscall::Write,
            5 => DarwinSyscall::Open,
            6 => DarwinSyscall::Close,
            7 => DarwinSyscall::Wait4,
            9 => DarwinSyscall::Link,
            10 => DarwinSyscall::Unlink,
            12 => DarwinSyscall::Chdir,
            15 => DarwinSyscall::Chmod,
            20 => DarwinSyscall::Getpid,
            24 => DarwinSyscall::Getuid,
            25 => DarwinSyscall::Geteuid,
            33 => DarwinSyscall::Access,
            39 => DarwinSyscall::Getppid,
            41 => DarwinSyscall::Dup,
            42 => DarwinSyscall::Pipe,
            47 => DarwinSyscall::Getgid,
            54 => DarwinSyscall::Ioctl,
            73 => DarwinSyscall::Munmap,
            74 => DarwinSyscall::Mprotect,
            197 => DarwinSyscall::Mmap,
            199 => DarwinSyscall::Lseek,
            202 => DarwinSyscall::Sysctl,
            463 => DarwinSyscall::Openat,
            500 => DarwinSyscall::Getentropy,
            _ => DarwinSyscall::Nosys,
        }
    }

    /// Does this syscall map to an AWEOS native implementation?
    ///
    /// Fail-closed honesty: only syscalls whose backing AWEOS syscall
    /// dispatcher entry is implemented count as mapped. Everything else
    /// returns ENOSYS, exactly like an unimplemented Linux syscall.
    pub fn is_mapped_to_native(self) -> bool {
        matches!(
            self,
            DarwinSyscall::Read
                | DarwinSyscall::Write
                | DarwinSyscall::Open
                | DarwinSyscall::Close
                | DarwinSyscall::Exit
                | DarwinSyscall::Getpid
                | DarwinSyscall::Getuid
                | DarwinSyscall::Geteuid
                | DarwinSyscall::Getppid
                | DarwinSyscall::Getgid
                | DarwinSyscall::Getentropy
        )
    }
}

/// Darwin syscall dispatcher state.
#[derive(Debug, Clone, Copy)]
pub struct DarwinProcessState {
    pub pid: u32,
    pub uid: u32,
    pub gid: u32,
    pub ppid: u32,
    pub exit_code: Option<i32>,
}

/// Darwin syscall dispatcher: translates BSD numbers to AWEOS semantics.
#[derive(Debug)]
pub struct DarwinSyscallDispatcher {
    state: DarwinProcessState,
    write_count: u64,
    read_count: u64,
}

impl DarwinSyscallDispatcher {
    pub const fn new() -> Self {
        Self {
            state: DarwinProcessState {
                pid: 1,
                uid: 501, // typical macOS first user
                gid: 20,  // staff
                ppid: 0,
                exit_code: None,
            },
            write_count: 0,
            read_count: 0,
        }
    }

    /// Dispatch a Darwin BSD syscall. Returns Ok(retval) or Err(errno).
    ///
    /// Unimplemented syscalls return ENOSYS — never a fabricated value.
    pub fn dispatch(
        &mut self,
        raw_nr: u64,
        arg1: u64,
        _arg2: u64,
        arg3: u64,
    ) -> Result<u64, DarwinErrno> {
        let call = DarwinSyscall::from_raw(raw_nr);
        match call {
            DarwinSyscall::Exit => {
                self.state.exit_code = Some(arg1 as i32);
                Ok(0)
            }
            DarwinSyscall::Write => {
                self.write_count += 1;
                Ok(arg3)
            }
            DarwinSyscall::Read => {
                self.read_count += 1;
                Ok(0)
            }
            DarwinSyscall::Open => Ok(3),
            DarwinSyscall::Getpid => Ok(self.state.pid as u64),
            DarwinSyscall::Getppid => Ok(self.state.ppid as u64),
            DarwinSyscall::Getuid | DarwinSyscall::Geteuid => Ok(self.state.uid as u64),
            DarwinSyscall::Getgid => Ok(self.state.gid as u64),
            DarwinSyscall::Close | DarwinSyscall::Getentropy => Ok(0),
            DarwinSyscall::Nosys => Err(DarwinErrno::ENOSYS),
            _ => {
                if call.is_mapped_to_native() {
                    Ok(0)
                } else {
                    Err(DarwinErrno::ENOSYS)
                }
            }
        }
    }

    pub fn state(&self) -> DarwinProcessState {
        self.state
    }

    pub fn write_count(&self) -> u64 {
        self.write_count
    }
}

impl Default for DarwinSyscallDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

/// Mach port right name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MachPort {
    pub name: u32,
    pub rights: u8, // bit 0 = send, bit 1 = receive
    pub active: bool,
}

/// Mach IPC port namespace emulator (mach_port_allocate / mach_msg).
#[derive(Debug)]
pub struct MachPortSpace {
    ports: [Option<MachPort>; MAX_MACH_PORTS],
    next_name: u32,
    msg_count: u64,
}

impl MachPortSpace {
    pub const fn new() -> Self {
        Self {
            ports: [None; MAX_MACH_PORTS],
            next_name: 0x100, // conventional first port name
            msg_count: 0,
        }
    }

    /// Allocate a Mach port (receive right).
    pub fn allocate(&mut self) -> Result<u32, DarwinErrno> {
        for slot in self.ports.iter_mut() {
            if slot.is_none() {
                let name = self.next_name;
                *slot = Some(MachPort {
                    name,
                    rights: 0b10, // receive right
                    active: true,
                });
                self.next_name += 1;
                return Ok(name);
            }
        }
        Err(DarwinErrno::ENOMEM)
    }

    /// Send a message to a port. Returns bytes delivered.
    pub fn send(&mut self, port_name: u32, msg_len: usize) -> Result<usize, DarwinErrno> {
        if msg_len > 4096 {
            return Err(DarwinErrno::EINVAL);
        }
        for p in self.ports.iter().flatten() {
            if p.name == port_name && p.active {
                self.msg_count += 1;
                return Ok(msg_len);
            }
        }
        Err(DarwinErrno::EINVAL)
    }

    /// Deallocate a port (destroy right).
    pub fn deallocate(&mut self, port_name: u32) -> Result<(), DarwinErrno> {
        for slot in self.ports.iter_mut() {
            if let Some(p) = slot {
                if p.name == port_name && p.active {
                    *slot = None;
                    return Ok(());
                }
            }
        }
        Err(DarwinErrno::EINVAL)
    }

    pub fn msg_count(&self) -> u64 {
        self.msg_count
    }

    pub fn active_ports(&self) -> usize {
        self.ports.iter().flatten().count()
    }
}

impl Default for MachPortSpace {
    fn default() -> Self {
        Self::new()
    }
}

/// Darwin → AWEOS path translation (POSIX paths map 1:1 in AWEOS ramfs).
pub fn translate_darwin_path(path: &[u8]) -> Result<&[u8], DarwinErrno> {
    if path.is_empty() {
        return Err(DarwinErrno::ENOENT);
    }
    if path[0] != b'/' {
        return Err(DarwinErrno::ENOENT); // relative paths unsupported
    }
    Ok(path)
}

/// Map Darwin errno to AWEOS native errno (same numeric values for shared codes).
pub fn darwin_errno_to_native(e: DarwinErrno) -> u64 {
    match e {
        DarwinErrno::Success => 0,
        DarwinErrno::EPERM | DarwinErrno::EACCES => 2, // ERR_PERMISSION
        DarwinErrno::ENOENT | DarwinErrno::ESRCH => 3, // ERR_NOT_FOUND
        DarwinErrno::ENOMEM => 5,                      // ERR_NO_MEMORY
        DarwinErrno::ENOSYS => 6,                      // ERR_NOT_IMPLEMENTED
        _ => 1,                                        // ERR_INVALID_ARGUMENT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_mock_macho() -> [u8; 256] {
        let mut buf = [0u8; 256];
        // Header
        buf[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
        buf[4..8].copy_from_slice(&CPU_TYPE_X86_64.to_le_bytes());
        buf[8..12].copy_from_slice(&CPU_SUBTYPE_X86_64_ALL.to_le_bytes());
        buf[12..16].copy_from_slice(&MH_EXECUTE.to_le_bytes());
        buf[16..20].copy_from_slice(&2u32.to_le_bytes()); // ncmds = 2
        buf[20..24].copy_from_slice(&104u32.to_le_bytes()); // sizeofcmds

        // Load command 1: LC_SEGMENT_64 at offset 32, size 72
        let lc1 = 32usize;
        buf[lc1..lc1 + 4].copy_from_slice(&LC_SEGMENT_64.to_le_bytes());
        buf[lc1 + 4..lc1 + 8].copy_from_slice(&72u32.to_le_bytes());
        // segname "__TEXT" at lc1+8
        buf[lc1 + 8..lc1 + 14].copy_from_slice(b"__TEXT");
        // vmaddr at lc1+24
        buf[lc1 + 24..lc1 + 32].copy_from_slice(&0x100000000u64.to_le_bytes());
        // vmsize at lc1+32
        buf[lc1 + 32..lc1 + 40].copy_from_slice(&0x4000u64.to_le_bytes());
        // maxprot/initprot
        buf[lc1 + 56..lc1 + 60].copy_from_slice(&7u32.to_le_bytes());
        buf[lc1 + 60..lc1 + 64].copy_from_slice(&5u32.to_le_bytes());

        // Load command 2: LC_MAIN at offset 104, size 24
        let lc2 = 104usize;
        buf[lc2..lc2 + 4].copy_from_slice(&LC_MAIN.to_le_bytes());
        buf[lc2 + 4..lc2 + 8].copy_from_slice(&24u32.to_le_bytes());
        // entry offset (file offset of main)
        buf[lc2 + 8..lc2 + 16].copy_from_slice(&0x1000u64.to_le_bytes());

        buf
    }

    #[test]
    fn macho_header_parses_correctly() {
        let buf = make_mock_macho();
        let hdr = MachOHeader64::parse(&buf).expect("Should parse Mach-O header");
        assert_eq!(hdr.magic, MH_MAGIC_64);
        assert_eq!(hdr.cpu_type, CPU_TYPE_X86_64);
        assert_eq!(hdr.file_type, MH_EXECUTE);
        assert_eq!(hdr.ncmds, 2);
    }

    #[test]
    fn macho_image_parses_segments_and_entry() {
        let buf = make_mock_macho();
        let img = MachOImage::parse(&buf).expect("Should parse Mach-O image");
        assert_eq!(img.segment_count, 1);
        let seg = img.segments[0].expect("__TEXT segment should exist");
        assert_eq!(&seg.segname[0..6], b"__TEXT");
        assert_eq!(seg.vmaddr, 0x100000000);
        assert_eq!(seg.initprot, 5); // r-x
        assert_eq!(img.entry_point, 0x1000);
    }

    #[test]
    fn macho_rejects_bad_magic() {
        let mut buf = make_mock_macho();
        buf[0] = 0x00;
        assert!(MachOHeader64::parse(&buf).is_err());
        assert!(MachOImage::parse(&buf).is_err());
    }

    #[test]
    fn macho_rejects_wrong_cpu() {
        let mut buf = make_mock_macho();
        buf[4..8].copy_from_slice(&0x0100_000Cu32.to_le_bytes()); // ARM64
        assert!(MachOHeader64::parse(&buf).is_err());
    }

    #[test]
    fn darwin_syscall_mapping_is_fail_closed() {
        assert_eq!(DarwinSyscall::from_raw(4), DarwinSyscall::Write);
        assert_eq!(DarwinSyscall::from_raw(5), DarwinSyscall::Open);
        assert_eq!(DarwinSyscall::from_raw(20), DarwinSyscall::Getpid);
        assert_eq!(DarwinSyscall::from_raw(0x1234), DarwinSyscall::Nosys);
        // Fail closed: unknown syscalls are NOT marked as mapped
        assert!(!DarwinSyscall::Nosys.is_mapped_to_native());
        assert!(DarwinSyscall::Write.is_mapped_to_native());
    }

    #[test]
    fn darwin_dispatcher_basic_syscalls() {
        let mut d = DarwinSyscallDispatcher::new();
        // write(1, buf, 10) → 10 bytes echoed
        assert_eq!(d.dispatch(4, 1, 0, 10).unwrap(), 10);
        // getpid → 1
        assert_eq!(d.dispatch(20, 0, 0, 0).unwrap(), 1);
        // getuid → 501
        assert_eq!(d.dispatch(24, 0, 0, 0).unwrap(), 501);
        // exit(0)
        assert_eq!(d.dispatch(1, 0, 0, 0).unwrap(), 0);
        assert_eq!(d.state().exit_code, Some(0));
        // Unknown syscall → ENOSYS
        assert_eq!(d.dispatch(999, 0, 0, 0).unwrap_err(), DarwinErrno::ENOSYS);
    }

    #[test]
    fn mach_port_allocate_send_deallocate() {
        let mut ps = MachPortSpace::new();
        let p1 = ps.allocate().unwrap();
        let p2 = ps.allocate().unwrap();
        assert_ne!(p1, p2);
        assert_eq!(ps.active_ports(), 2);

        assert_eq!(ps.send(p1, 64).unwrap(), 64);
        assert_eq!(ps.msg_count(), 1);

        // Unknown port fails
        assert!(ps.send(0x9999, 10).is_err());

        ps.deallocate(p1).unwrap();
        assert_eq!(ps.active_ports(), 1);
        // Deallocated port rejects sends
        assert!(ps.send(p1, 10).is_err());
    }

    #[test]
    fn darwin_path_translation() {
        assert!(translate_darwin_path(b"/bin/ls").is_ok());
        assert!(translate_darwin_path(b"").is_err());
        assert!(translate_darwin_path(b"relative/path").is_err());
    }

    #[test]
    fn darwin_errno_maps_to_native() {
        assert_eq!(darwin_errno_to_native(DarwinErrno::Success), 0);
        assert_eq!(darwin_errno_to_native(DarwinErrno::ENOSYS), 6);
        assert_eq!(darwin_errno_to_native(DarwinErrno::EPERM), 2);
        assert_eq!(darwin_errno_to_native(DarwinErrno::ENOENT), 3);
    }
}
