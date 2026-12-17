#![no_std]

//! Bounded in-memory filesystem (ramfs) for the cell processes: a
//! fixed table of embedded read-only files plus a bounded writable
//! overlay under `/tmp/`, addressed by absolute path and looked up
//! by the `Open`/`Read`/`Close`/`Seek`, `Create`/`Write`/`Truncate`/
//! `Unlink`, `Stat`/`ReadDir`, `Mkdir`/`Rmdir`/`Rename`, and `SpawnPath`
//! syscalls
//! (`crate::syscall`). This is the first real filesystem the Ring 3
//! programs can use — `/bin/*` are the actual ELF64 user programs
//! assembled by `kernel/build.rs`, `/etc/*` are text files a
//! program can `Open` + `Read`, `/tmp/*` are files a program can
//! create and write — not a mock: `SpawnPath` resolves and loads
//! the ELF bytes stored here, and `Read`/`Write` copy bytes between
//! here and validated user memory.
//!
//! Fail-closed by construction:
//! - Paths must be absolute, bounded ([`MAX_PATH_LEN`]), and made of
//!   `[A-Za-z0-9._-/]` only. Relative paths, `.`/`..` components
//!   (traversal), empty components (`//`), a trailing `/`, NUL or
//!   backslash bytes, and non-ASCII bytes are all
//!   [`RamFsError::InvalidPath`] — there is no normalization step a
//!   crafted path could slip through, lookup is exact-match only.
//! - The table itself is validated ([`RamFs::validate_table`]):
//!   at most [`MAX_FILES`] files, each at most [`MAX_FILE_BYTES`],
//!   at most [`MAX_TOTAL_BYTES`] in total, every path valid, no
//!   duplicate paths. The boot path refuses to proceed if the
//!   embedded table ever fails validation.
//! - The embedded base table is read-only: no syscall can create,
//!   write, truncate, or unlink a base file, and writable files can
//!   only be created under [`WRITABLE_PREFIX`] (`/tmp/`), so a Ring 3
//!   program can never replace a `/bin/*` program or an `/etc/*`
//!   file. The overlay is bounded ([`MAX_WRITABLE_FILES`] files of
//!   at most [`MAX_WRITABLE_FILE_BYTES`] each); a write that would
//!   pass the per-file cap is refused whole, never partially
//!   applied past the bound.
//!
//! Honest scope: base files are embedded at kernel build time (an
//! initramfs-style image linked into the kernel, not loaded from a
//! disk) and writable files live only in RAM; base directories are
//! derived from path prefixes (plus the always-present `/tmp`),
//! while `Mkdir` creates real bounded directory objects under
//! `/tmp/` (`Rmdir` removes them again, but only while empty,
//! `Rename` moves overlay files/directories within `/tmp/`,
//! rewriting every descendant path of a renamed directory, and
//! the shell `cp` copies a base/overlay file into a new `/tmp/`
//! file without ever overwriting), no
//! permissions/ownership beyond the read-only base vs writable
//! `/tmp` split, no persistence across reboot, and no relation to
//! the storage-service VFS contracts in `crate::storage` (those
//! remain unwired).

/// Maximum number of files in the table.
pub const MAX_FILES: usize = 16;
/// Maximum size of one file.
pub const MAX_FILE_BYTES: usize = 64 * 1024;
/// Maximum combined size of all files.
pub const MAX_TOTAL_BYTES: usize = 256 * 1024;
/// Maximum path length in bytes (excluding any NUL terminator).
pub const MAX_PATH_LEN: usize = 63;
/// Maximum number of writable overlay files.
pub const MAX_WRITABLE_FILES: usize = 8;
/// Maximum size of one writable overlay file.
pub const MAX_WRITABLE_FILE_BYTES: usize = 8192;
/// Maximum number of `Mkdir`-created overlay directories.
pub const MAX_WRITABLE_DIRS: usize = 4;
/// The only prefix writable files may be created under. The base
/// table has no file under it, so the overlay can never shadow an
/// embedded program or config file.
pub const WRITABLE_PREFIX: &[u8] = b"/tmp/";

/// Why a ramfs operation was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RamFsError {
    /// Path is not a well-formed absolute ramfs path (relative,
    /// traversal component, empty component, too long, bad bytes).
    InvalidPath,
    /// Well-formed path, but no such file in the table.
    NotFound,
    /// The table itself violates a bound (count/size/total/
    /// duplicate/invalid stored path). Never returned for a
    /// well-formed boot table; exists so validation fails closed.
    InvalidTable,
    /// A create/write/truncate/unlink named a path outside the
    /// writable `/tmp/` area (including every embedded base file).
    ReadOnly,
    /// A write/truncate would pass [`MAX_WRITABLE_FILE_BYTES`].
    /// Refused whole; the file is unchanged.
    TooLarge,
    /// Every writable overlay slot is in use.
    Full,
    /// `ReadDir`/`Stat` named a regular file where a directory was
    /// required, or a path with no directory prefix.
    NotDirectory,
    /// A `Seek` whence is unknown, or the resulting offset would be
    /// before 0 or past [`MAX_FILE_BYTES`]. The descriptor offset
    /// is unchanged.
    InvalidSeek,
    /// `Mkdir`/`Create` named a path that already exists as a
    /// directory or file, or a `Rename` destination already exists
    /// (file, `Mkdir` directory, or prefix-implied directory);
    /// nothing was changed.
    AlreadyExists,
    /// `Rmdir` named a directory that still has children (overlay
    /// files and/or `Mkdir` directories below it); nothing was
    /// changed.
    NotEmpty,
}

/// Compute a `Seek` target offset: `delta` (signed) relative to the
/// start (`whence` 0), the descriptor's `current` offset (1), or the
/// file `size` (2) — the `syscall::SEEK_*` encoding, spelled out so
/// this pure decision stays usable without the ABI module. Past-EOF
/// targets are allowed up to [`MAX_FILE_BYTES`]; anything before 0,
/// past that bound, or with an unknown whence is
/// [`RamFsError::InvalidSeek`] (checked arithmetic, never wraps).
pub fn seek_offset(
    current: usize,
    size: usize,
    delta: i64,
    whence: u64,
) -> Result<usize, RamFsError> {
    let base = match whence {
        0 => 0i128,
        1 => current as i128,
        2 => size as i128,
        _ => return Err(RamFsError::InvalidSeek),
    };
    let target = base + delta as i128;
    if target < 0 || target > MAX_FILE_BYTES as i128 {
        return Err(RamFsError::InvalidSeek);
    }
    Ok(target as usize)
}

/// Whether a `Stat`/`ReadDir` result is a regular file or a
/// (prefix-derived) directory. Values are the syscall ABI encoding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    File = 0,
    Directory = 1,
}

/// Metadata `Stat` reports for one path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileStat {
    /// File size in bytes (0 for directories).
    pub size: usize,
    pub kind: FileKind,
    /// True only for writable overlay files and the `/tmp`
    /// directory itself.
    pub writable: bool,
    /// Immediate child count for directories (0 for files).
    pub children: usize,
}

/// One `ReadDir` entry: an immediate child of the listed directory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DirEntry {
    name: [u8; MAX_PATH_LEN],
    name_len: usize,
    pub size: usize,
    pub kind: FileKind,
    pub writable: bool,
}

impl DirEntry {
    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
}

/// One file in the unified listing (`ls`): full path plus metadata.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EntryInfo {
    path: [u8; MAX_PATH_LEN],
    path_len: usize,
    pub size: usize,
    pub writable: bool,
}

impl EntryInfo {
    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }
}

/// Which store an open descriptor refers to. The writable variant
/// carries the slot generation at open/create time: after an
/// unlink + recreate reuses the slot, a stale descriptor's
/// generation no longer matches and its reads/writes fail closed
/// instead of aliasing the new file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileRef {
    Base(usize),
    Writable(usize, u64),
}

/// One embedded file: exact-match absolute path + contents.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RamFile {
    pub path: &'static str,
    pub data: &'static [u8],
}

impl RamFile {
    pub const fn new(path: &'static str, data: &'static [u8]) -> Self {
        Self { path, data }
    }
}

/// A bounded read-only filesystem over a static file table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RamFs {
    files: &'static [RamFile],
}

/// Validate a candidate path. Absolute, 2..=[`MAX_PATH_LEN`] bytes,
/// `[A-Za-z0-9._-/]` only, no empty / `.` / `..` components, no
/// trailing `/`. Anything else is refused, never normalized.
pub fn validate_path(path: &[u8]) -> Result<(), RamFsError> {
    if path.len() < 2 || path.len() > MAX_PATH_LEN || path[0] != b'/' {
        return Err(RamFsError::InvalidPath);
    }
    if path[path.len() - 1] == b'/' {
        return Err(RamFsError::InvalidPath);
    }
    // Component-wise check: split on '/', the leading '/' yields an
    // empty first component which is the root marker, every later
    // component must be a real name (not "", ".", or "..").
    let mut component_start = 1usize;
    let mut index = 1usize;
    while index <= path.len() {
        if index == path.len() || path[index] == b'/' {
            let component = &path[component_start..index];
            if component.is_empty() || component == b"." || component == b".." {
                return Err(RamFsError::InvalidPath);
            }
            component_start = index + 1;
        } else {
            let byte = path[index];
            let allowed = byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-');
            if !allowed {
                return Err(RamFsError::InvalidPath);
            }
        }
        index += 1;
    }
    Ok(())
}

impl RamFs {
    pub const fn new(files: &'static [RamFile]) -> Self {
        Self { files }
    }

    pub fn files(&self) -> &'static [RamFile] {
        self.files
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn total_bytes(&self) -> usize {
        self.files.iter().map(|file| file.data.len()).sum()
    }

    /// Validate the table against every bound. Called on the boot
    /// table before any process can use the filesystem; a failure
    /// there is a kernel build bug and must stop the cell phase,
    /// not be papered over.
    pub fn validate_table(&self) -> Result<(), RamFsError> {
        if self.files.is_empty() || self.files.len() > MAX_FILES {
            return Err(RamFsError::InvalidTable);
        }
        let mut total = 0usize;
        for (index, file) in self.files.iter().enumerate() {
            validate_path(file.path.as_bytes()).map_err(|_| RamFsError::InvalidTable)?;
            if file.data.len() > MAX_FILE_BYTES {
                return Err(RamFsError::InvalidTable);
            }
            total = total
                .checked_add(file.data.len())
                .ok_or(RamFsError::InvalidTable)?;
            if total > MAX_TOTAL_BYTES {
                return Err(RamFsError::InvalidTable);
            }
            // No duplicate paths: exact-match lookup must be unique.
            if self.files[..index]
                .iter()
                .any(|earlier| earlier.path == file.path)
            {
                return Err(RamFsError::InvalidTable);
            }
        }
        Ok(())
    }

    /// Exact-match lookup by path, returning the table index (what
    /// an open-file descriptor stores) and the file contents.
    pub fn lookup_index(&self, path: &[u8]) -> Result<(usize, &'static [u8]), RamFsError> {
        validate_path(path)?;
        for (index, file) in self.files.iter().enumerate() {
            if file.path.as_bytes() == path {
                return Ok((index, file.data));
            }
        }
        Err(RamFsError::NotFound)
    }

    /// Exact-match lookup by path.
    pub fn lookup(&self, path: &[u8]) -> Result<&'static [u8], RamFsError> {
        self.lookup_index(path).map(|(_, data)| data)
    }

    /// Contents of table entry `index` (an open descriptor's file).
    pub fn file_data(&self, index: usize) -> Option<&'static [u8]> {
        self.files.get(index).map(|file| file.data)
    }

    /// Read up to `out.len()` bytes of file `index` starting at
    /// `offset`, returning how many were copied. EOF semantics: an
    /// offset at or past end-of-file returns `Ok(0)`, as does a
    /// zero-length `out` (which copies nothing and is not EOF
    /// evidence). A stale/out-of-range index fails closed.
    pub fn read_at(
        &self,
        index: usize,
        offset: usize,
        out: &mut [u8],
    ) -> Result<usize, RamFsError> {
        let data = self.file_data(index).ok_or(RamFsError::NotFound)?;
        if offset >= data.len() || out.is_empty() {
            return Ok(0);
        }
        let count = out.len().min(data.len() - offset);
        out[..count].copy_from_slice(&data[offset..offset + count]);
        Ok(count)
    }
}

/// Validate a directory path for `Stat`/`ReadDir`: the root `/`
/// itself, or any well-formed file path used as a prefix (`/bin`,
/// `/tmp`, ...). Traversal/malformed paths are refused exactly as
/// for files; there is no normalization.
pub fn validate_dir_path(path: &[u8]) -> Result<(), RamFsError> {
    if path == b"/" {
        return Ok(());
    }
    validate_path(path)
}

fn is_writable_path(path: &[u8]) -> bool {
    path.len() > WRITABLE_PREFIX.len() && path.starts_with(WRITABLE_PREFIX)
}

/// One writable overlay slot. `generation` changes every time the
/// slot is (re)created after an unlink, so stale descriptors are
/// detectable; truncating an existing file keeps its generation.
#[derive(Clone, Copy)]
struct WritableEntry {
    present: bool,
    generation: u64,
    path_len: usize,
    path: [u8; MAX_PATH_LEN],
    len: usize,
    data: [u8; MAX_WRITABLE_FILE_BYTES],
}

impl WritableEntry {
    const fn empty() -> Self {
        Self {
            present: false,
            generation: 0,
            path_len: 0,
            path: [0; MAX_PATH_LEN],
            len: 0,
            data: [0; MAX_WRITABLE_FILE_BYTES],
        }
    }

    fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }
}

/// The bounded writable overlay: fixed slots, no allocation.
/// Pure decision logic (host-tested); the bare-metal global
/// instance is [`with_global_writable`] / [`global_view`].
pub struct WritableRamFs {
    entries: [WritableEntry; MAX_WRITABLE_FILES],
    dirs: [WritableEntry; MAX_WRITABLE_DIRS],
    next_generation: u64,
}

impl WritableRamFs {
    pub const fn new() -> Self {
        Self {
            entries: [const { WritableEntry::empty() }; MAX_WRITABLE_FILES],
            dirs: [const { WritableEntry::empty() }; MAX_WRITABLE_DIRS],
            next_generation: 1,
        }
    }

    pub fn file_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.present).count()
    }

    pub fn total_bytes(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.present)
            .map(|entry| entry.len)
            .sum()
    }

    fn find(&self, path: &[u8]) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.present && entry.path() == path)
    }

    /// Exact-match lookup, returning the slot, its generation, and
    /// the current contents.
    pub fn lookup(&self, path: &[u8]) -> Option<(usize, u64, &[u8])> {
        let index = self.find(path)?;
        let entry = &self.entries[index];
        Some((index, entry.generation, &entry.data[..entry.len]))
    }

    /// Contents of slot `index` if it still holds generation
    /// `generation` (an open descriptor's file).
    pub fn file_data(&self, index: usize, generation: u64) -> Option<&[u8]> {
        let entry = self.entries.get(index)?;
        if entry.present && entry.generation == generation {
            Some(&entry.data[..entry.len])
        } else {
            None
        }
    }

    /// Create `path` (must be under `/tmp/`) or truncate it to
    /// empty if it already exists, returning `(slot, generation)`
    /// for the new descriptor. Outside `/tmp/` is
    /// [`RamFsError::ReadOnly`]; no free slot is
    /// [`RamFsError::Full`].
    pub fn create(&mut self, path: &[u8]) -> Result<(usize, u64), RamFsError> {
        validate_path(path)?;
        if !is_writable_path(path) {
            return Err(RamFsError::ReadOnly);
        }
        if self.is_dir(path) {
            return Err(RamFsError::AlreadyExists);
        }
        if let Some(index) = self.find(path) {
            // Truncate in place; generation is kept so descriptors
            // opened before the truncate see the (now empty) file,
            // not a stale-generation refusal.
            self.entries[index].len = 0;
            return Ok((index, self.entries[index].generation));
        }
        let Some(index) = self.entries.iter().position(|entry| !entry.present) else {
            return Err(RamFsError::Full);
        };
        let generation = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        let entry = &mut self.entries[index];
        entry.present = true;
        entry.generation = generation;
        entry.path_len = path.len();
        entry.path[..path.len()].copy_from_slice(path);
        entry.len = 0;
        Ok((index, generation))
    }

    /// Create an empty file at `path` (must be under `/tmp/`)
    /// only if nothing is there yet: an existing file, a
    /// `Mkdir` directory, or a prefix-implied directory is
    /// [`RamFsError::AlreadyExists`] and is left byte-for-byte
    /// unchanged — unlike [`Self::create`], this never truncates.
    /// Outside `/tmp/` is [`RamFsError::ReadOnly`]; no free slot
    /// is [`RamFsError::Full`]. This backs the shell `touch`
    /// command; the `Create` syscall keeps its truncate
    /// semantics.
    pub fn create_new(&mut self, path: &[u8]) -> Result<(), RamFsError> {
        validate_path(path)?;
        if !is_writable_path(path) {
            return Err(RamFsError::ReadOnly);
        }
        if self.is_dir(path) || self.find(path).is_some() || self.has_descendant(path) {
            return Err(RamFsError::AlreadyExists);
        }
        self.create(path).map(|_| ())
    }

    /// Create-or-truncate `path` (must be under `/tmp/`) and
    /// replace its whole contents with `data`, returning the
    /// byte count. This backs the shell `echo text > <path>`
    /// redirect, with the same fail-closed shape as
    /// [`Self::copy`]: every check runs before any mutation, so
    /// a refusal never truncates or partially rewrites an
    /// existing file:
    ///
    /// * malformed/traversal path: [`RamFsError::InvalidPath`];
    /// * outside `/tmp/` -- `/tmp` itself and every base path
    ///   included: [`RamFsError::ReadOnly`], never overwritten;
    /// * `data` past [`MAX_WRITABLE_FILE_BYTES`]:
    ///   [`RamFsError::TooLarge`], refused whole;
    /// * `path` names a `Mkdir` or prefix-implied directory:
    ///   [`RamFsError::AlreadyExists`];
    /// * parent is not an existing directory (`/tmp`, a `Mkdir`
    ///   directory, or a prefix implied by an overlay entry,
    ///   exactly like [`Self::copy`]): [`RamFsError::NotFound`],
    ///   or [`RamFsError::NotDirectory`] if the parent is a file;
    /// * no free overlay slot for a new file:
    ///   [`RamFsError::Full`].
    ///
    /// An existing overlay file is truncated in place (slot and
    /// generation kept, like [`Self::create`]), so descriptors
    /// already open on it see the new contents.
    pub fn write_file(&mut self, path: &[u8], data: &[u8]) -> Result<usize, RamFsError> {
        validate_path(path)?;
        if !is_writable_path(path) {
            return Err(RamFsError::ReadOnly);
        }
        if data.len() > MAX_WRITABLE_FILE_BYTES {
            return Err(RamFsError::TooLarge);
        }
        self.check_write_target(path)?;
        // All refusals are behind us: create/truncate, then the
        // pre-checked write cannot fail on size or generation.
        let (index, generation) = self.create(path)?;
        self.write_at(index, generation, 0, data)
    }

    /// Append `data` to `path` (must be under `/tmp/`), creating
    /// the file if absent, and return `(bytes_appended,
    /// new_total_size)`. This backs the shell
    /// `echo text >> <path>` redirect, with the same
    /// fail-closed shape as [`Self::write_file`]: every check
    /// runs before any mutation, so a refusal never partially
    /// appends, truncates, or creates the file:
    ///
    /// * malformed/traversal path: [`RamFsError::InvalidPath`];
    /// * outside `/tmp/` -- `/tmp` itself and every base path
    ///   included: [`RamFsError::ReadOnly`], never appended to;
    /// * `data` alone, or existing size plus `data`, past
    ///   [`MAX_WRITABLE_FILE_BYTES`]: [`RamFsError::TooLarge`],
    ///   refused whole (the cap is on the resulting file, so a
    ///   near-cap file refuses even a small append that would
    ///   cross it; landing exactly on the cap is allowed);
    /// * `path` names a `Mkdir` or prefix-implied directory:
    ///   [`RamFsError::AlreadyExists`];
    /// * parent is not an existing directory (`/tmp`, a `Mkdir`
    ///   directory, or a prefix implied by an overlay entry,
    ///   exactly like [`Self::write_file`]):
    ///   [`RamFsError::NotFound`], or
    ///   [`RamFsError::NotDirectory`] if the parent is a file;
    /// * no free overlay slot for a new file:
    ///   [`RamFsError::Full`] (appending to an existing file
    ///   needs no slot and still works on a full overlay).
    ///
    /// An existing overlay file keeps its slot and generation,
    /// so descriptors already open on it see the appended
    /// contents. Empty `data` creates an absent file empty and
    /// leaves an existing file byte-for-byte unchanged.
    pub fn append_file(&mut self, path: &[u8], data: &[u8]) -> Result<(usize, usize), RamFsError> {
        validate_path(path)?;
        if !is_writable_path(path) {
            return Err(RamFsError::ReadOnly);
        }
        if data.len() > MAX_WRITABLE_FILE_BYTES {
            return Err(RamFsError::TooLarge);
        }
        self.check_write_target(path)?;
        if let Some(index) = self.find(path) {
            let existing_len = self.entries[index].len;
            let new_len = existing_len
                .checked_add(data.len())
                .ok_or(RamFsError::TooLarge)?;
            if new_len > MAX_WRITABLE_FILE_BYTES {
                return Err(RamFsError::TooLarge);
            }
            // Pre-checked: the write cannot fail on size or
            // generation, and the file is never truncated.
            let generation = self.entries[index].generation;
            self.write_at(index, generation, existing_len, data)?;
            Ok((data.len(), new_len))
        } else {
            // All refusals except Full are behind us, and
            // `create` itself mutates nothing on Full; the
            // pre-checked write then cannot fail.
            let (index, generation) = self.create(path)?;
            self.write_at(index, generation, 0, data)?;
            Ok((data.len(), data.len()))
        }
    }

    /// Shared target checks for [`Self::write_file`] and
    /// [`Self::append_file`]: `path` (already validated and
    /// under `/tmp/`) must not name a directory, and its parent
    /// must be an existing directory. Pure check; mutates
    /// nothing.
    fn check_write_target(&self, path: &[u8]) -> Result<(), RamFsError> {
        if self.is_dir(path) || (self.find(path).is_none() && self.has_descendant(path)) {
            return Err(RamFsError::AlreadyExists);
        }
        let parent = &path[..path.iter().rposition(|b| *b == b'/').unwrap_or(0)];
        let parent_is_dir = parent == b"/tmp" || self.is_dir(parent) || self.has_descendant(parent);
        if !parent_is_dir {
            return Err(if self.find(parent).is_some() {
                RamFsError::NotDirectory
            } else {
                RamFsError::NotFound
            });
        }
        Ok(())
    }

    /// Write `data` at `offset` in slot `index` (generation must
    /// match), zero-filling any gap past the current end and
    /// extending the file. Refused whole with
    /// [`RamFsError::TooLarge`] if `offset + data.len()` would pass
    /// [`MAX_WRITABLE_FILE_BYTES`]; the file is then unchanged.
    pub fn write_at(
        &mut self,
        index: usize,
        generation: u64,
        offset: usize,
        data: &[u8],
    ) -> Result<usize, RamFsError> {
        let entry = self
            .entries
            .get_mut(index)
            .filter(|entry| entry.present && entry.generation == generation)
            .ok_or(RamFsError::NotFound)?;
        let end = offset.checked_add(data.len()).ok_or(RamFsError::TooLarge)?;
        if end > MAX_WRITABLE_FILE_BYTES {
            return Err(RamFsError::TooLarge);
        }
        if offset > entry.len {
            entry.data[entry.len..offset].fill(0);
        }
        entry.data[offset..end].copy_from_slice(data);
        if end > entry.len {
            entry.len = end;
        }
        Ok(data.len())
    }

    /// Read up to `out.len()` bytes at `offset`; EOF semantics match
    /// [`RamFs::read_at`]. A stale generation fails closed.
    pub fn read_at(
        &self,
        index: usize,
        generation: u64,
        offset: usize,
        out: &mut [u8],
    ) -> Result<usize, RamFsError> {
        let data = self
            .file_data(index, generation)
            .ok_or(RamFsError::NotFound)?;
        if offset >= data.len() || out.is_empty() {
            return Ok(0);
        }
        let count = out.len().min(data.len() - offset);
        out[..count].copy_from_slice(&data[offset..offset + count]);
        Ok(count)
    }

    /// Resize slot `index` to `new_len` (zero-filling on growth).
    /// Past the per-file cap is [`RamFsError::TooLarge`], unchanged.
    pub fn truncate(
        &mut self,
        index: usize,
        generation: u64,
        new_len: usize,
    ) -> Result<(), RamFsError> {
        if new_len > MAX_WRITABLE_FILE_BYTES {
            return Err(RamFsError::TooLarge);
        }
        let entry = self
            .entries
            .get_mut(index)
            .filter(|entry| entry.present && entry.generation == generation)
            .ok_or(RamFsError::NotFound)?;
        if new_len > entry.len {
            entry.data[entry.len..new_len].fill(0);
        }
        entry.len = new_len;
        Ok(())
    }

    /// Remove `path` from the overlay. Outside `/tmp/` is
    /// [`RamFsError::ReadOnly`] (base files can never be unlinked);
    /// unknown is [`RamFsError::NotFound`]. Open descriptors keep a
    /// now-stale generation and fail closed on further I/O.
    pub fn unlink(&mut self, path: &[u8]) -> Result<(), RamFsError> {
        validate_path(path)?;
        if !is_writable_path(path) {
            return Err(RamFsError::ReadOnly);
        }
        let index = self.find(path).ok_or(RamFsError::NotFound)?;
        self.entries[index].present = false;
        self.entries[index].path_len = 0;
        self.entries[index].len = 0;
        Ok(())
    }
}

impl WritableRamFs {
    /// Whether `path` is a `Mkdir`-created overlay directory.
    pub fn is_dir(&self, path: &[u8]) -> bool {
        self.dirs
            .iter()
            .any(|entry| entry.present && entry.path() == path)
    }

    pub fn dir_count(&self) -> usize {
        self.dirs.iter().filter(|entry| entry.present).count()
    }

    /// Create a real directory object at `path` (must be under
    /// `/tmp/`). The parent must already be a directory: `/tmp`
    /// itself, a `Mkdir` directory, or a prefix implied by an
    /// existing overlay file below it. A file as parent is
    /// [`RamFsError::NotDirectory`], an unknown parent
    /// [`RamFsError::NotFound`], an existing file/directory at
    /// `path` [`RamFsError::AlreadyExists`], outside `/tmp/`
    /// [`RamFsError::ReadOnly`], no free slot [`RamFsError::Full`].
    /// Nothing changes on any refusal.
    pub fn mkdir(&mut self, path: &[u8]) -> Result<(), RamFsError> {
        validate_path(path)?;
        if !is_writable_path(path) {
            return Err(RamFsError::ReadOnly);
        }
        if self.is_dir(path) || self.find(path).is_some() {
            return Err(RamFsError::AlreadyExists);
        }
        let parent = &path[..path.iter().rposition(|b| *b == b'/').unwrap_or(0)];
        let parent_is_dir = parent == b"/tmp"
            || self.is_dir(parent)
            || self.entries.iter().filter(|e| e.present).any(|e| {
                let file = e.path();
                file.len() > parent.len() + 1
                    && file.starts_with(parent)
                    && file[parent.len()] == b'/'
            });
        if !parent_is_dir {
            return Err(if self.find(parent).is_some() {
                RamFsError::NotDirectory
            } else {
                RamFsError::NotFound
            });
        }
        let Some(index) = self.dirs.iter().position(|entry| !entry.present) else {
            return Err(RamFsError::Full);
        };
        let entry = &mut self.dirs[index];
        entry.present = true;
        entry.path_len = path.len();
        entry.path[..path.len()].copy_from_slice(path);
        entry.len = 0;
        Ok(())
    }

    /// Remove the `Mkdir`-created directory at `path`, freeing its
    /// slot for a later `Mkdir`. Only an empty directory object
    /// created by [`Self::mkdir`] can be removed: a directory with
    /// any overlay file or `Mkdir` directory below it (including a
    /// merely prefix-implied directory) is
    /// [`RamFsError::NotEmpty`], a regular file at `path` is
    /// [`RamFsError::NotDirectory`], an unknown path
    /// [`RamFsError::NotFound`], and anything outside `/tmp/` --
    /// `/tmp` itself and every built-in/base directory included --
    /// [`RamFsError::ReadOnly`]. Nothing changes on any refusal.
    pub fn rmdir(&mut self, path: &[u8]) -> Result<(), RamFsError> {
        validate_path(path)?;
        if !is_writable_path(path) {
            return Err(RamFsError::ReadOnly);
        }
        if self.find(path).is_some() {
            return Err(RamFsError::NotDirectory);
        }
        let has_child = self
            .entries
            .iter()
            .chain(self.dirs.iter())
            .filter(|entry| entry.present)
            .any(|entry| {
                let child = entry.path();
                child.len() > path.len() + 1 && child.starts_with(path) && child[path.len()] == b'/'
            });
        if has_child {
            return Err(RamFsError::NotEmpty);
        }
        let index = self
            .dirs
            .iter()
            .position(|entry| entry.present && entry.path() == path)
            .ok_or(RamFsError::NotFound)?;
        self.dirs[index].present = false;
        self.dirs[index].path_len = 0;
        self.dirs[index].len = 0;
        Ok(())
    }

    /// Whether any overlay file or `Mkdir` directory lives strictly
    /// below `path` (so `path` is a prefix-implied directory).
    fn has_descendant(&self, path: &[u8]) -> bool {
        self.entries
            .iter()
            .chain(self.dirs.iter())
            .filter(|entry| entry.present)
            .any(|entry| {
                let child = entry.path();
                child.len() > path.len() + 1 && child.starts_with(path) && child[path.len()] == b'/'
            })
    }

    /// Move the overlay entry at `src` to `dst`, both under
    /// `/tmp/`. A regular file moves alone (its slot and generation
    /// are kept, so descriptors already open on it follow the file
    /// to its new name, POSIX-style). A `Mkdir` directory -- or a
    /// merely prefix-implied directory -- moves with its whole
    /// subtree: the directory object (if any) and every descendant
    /// file/subdirectory path is rewritten under `dst`, which the
    /// path-string overlay model supports honestly, including
    /// across directories. Nothing is ever overwritten and nothing
    /// changes on any refusal (all checks, including the rewritten
    /// descendant path lengths, run before any mutation):
    ///
    /// * either path malformed/traversal: [`RamFsError::InvalidPath`];
    /// * either path outside `/tmp/` -- `/tmp` itself and every
    ///   base file/directory included: [`RamFsError::ReadOnly`];
    /// * `src` names no overlay file/directory:
    ///   [`RamFsError::NotFound`];
    /// * `dst` already exists as a file, `Mkdir` directory, or
    ///   prefix-implied directory (including `dst == src`):
    ///   [`RamFsError::AlreadyExists`];
    /// * a directory renamed into its own subtree:
    ///   [`RamFsError::InvalidPath`];
    /// * `dst`'s parent is not an existing directory (`/tmp`, a
    ///   `Mkdir` directory, or a prefix implied by an overlay
    ///   entry): [`RamFsError::NotFound`], or
    ///   [`RamFsError::NotDirectory`] if the parent is a file;
    /// * a rewritten descendant path would exceed
    ///   [`MAX_PATH_LEN`]: [`RamFsError::InvalidPath`].
    pub fn rename(&mut self, src: &[u8], dst: &[u8]) -> Result<(), RamFsError> {
        validate_path(src)?;
        validate_path(dst)?;
        if !is_writable_path(src) || !is_writable_path(dst) {
            return Err(RamFsError::ReadOnly);
        }
        // A file at `src` takes precedence over any prefix-implied
        // directory there (matching `FsView::stat`/`readdir`): only
        // the file moves, entries below the old path stay put.
        let src_file = self.find(src);
        let src_is_dir = src_file.is_none() && (self.is_dir(src) || self.has_descendant(src));
        if src_file.is_none() && !src_is_dir {
            return Err(RamFsError::NotFound);
        }
        if src_is_dir && dst.len() > src.len() + 1 && dst.starts_with(src) && dst[src.len()] == b'/'
        {
            return Err(RamFsError::InvalidPath);
        }
        if self.find(dst).is_some() || self.is_dir(dst) || self.has_descendant(dst) {
            return Err(RamFsError::AlreadyExists);
        }
        let parent = &dst[..dst.iter().rposition(|b| *b == b'/').unwrap_or(0)];
        let parent_is_dir = parent == b"/tmp" || self.is_dir(parent) || self.has_descendant(parent);
        if !parent_is_dir {
            return Err(if self.find(parent).is_some() {
                RamFsError::NotDirectory
            } else {
                RamFsError::NotFound
            });
        }
        if let Some(index) = src_file {
            let entry = &mut self.entries[index];
            entry.path_len = dst.len();
            entry.path[..dst.len()].copy_from_slice(dst);
            return Ok(());
        }
        // Directory subtree: pre-check every rewritten path length
        // before mutating anything, so a refusal is whole.
        for entry in self
            .entries
            .iter()
            .chain(self.dirs.iter())
            .filter(|entry| entry.present)
        {
            let path = entry.path();
            let in_subtree = path == src
                || (path.len() > src.len() + 1 && path.starts_with(src) && path[src.len()] == b'/');
            if in_subtree && dst.len() + (path.len() - src.len()) > MAX_PATH_LEN {
                return Err(RamFsError::InvalidPath);
            }
        }
        for entry in self.entries.iter_mut().chain(self.dirs.iter_mut()) {
            if !entry.present {
                continue;
            }
            let old_len = entry.path_len;
            let in_subtree = {
                let path = &entry.path[..old_len];
                path == src
                    || (path.len() > src.len() + 1
                        && path.starts_with(src)
                        && path[src.len()] == b'/')
            };
            if !in_subtree {
                continue;
            }
            let suffix_len = old_len - src.len();
            let mut suffix = [0u8; MAX_PATH_LEN];
            suffix[..suffix_len].copy_from_slice(&entry.path[src.len()..old_len]);
            entry.path[..dst.len()].copy_from_slice(dst);
            entry.path[dst.len()..dst.len() + suffix_len].copy_from_slice(&suffix[..suffix_len]);
            entry.path_len = dst.len() + suffix_len;
        }
        Ok(())
    }
}

impl WritableRamFs {
    /// Copy the regular file at `src` (embedded base or overlay)
    /// to a new overlay file at `dst`, returning the byte count.
    /// The source is left byte-for-byte unchanged and nothing is
    /// ever overwritten: this backs the shell `cp` command, with
    /// the same fail-closed shape as [`Self::rename`] /
    /// [`Self::create_new`]. Nothing changes on any refusal (all
    /// checks run before the destination slot is allocated):
    ///
    /// * either path malformed/traversal: [`RamFsError::InvalidPath`];
    /// * `dst` outside `/tmp/` -- `/tmp` itself and every base
    ///   path included: [`RamFsError::ReadOnly`] (`src` may name a
    ///   base file; copying out of the read-only base is the point);
    /// * `src` names no file: [`RamFsError::NotFound`], or
    ///   [`RamFsError::NotDirectory`] if it names a directory
    ///   (base prefix, `/tmp`, a `Mkdir` directory, or a merely
    ///   prefix-implied overlay directory) -- directories are
    ///   never copied, recursively or otherwise;
    /// * `dst` already exists as a file, `Mkdir` directory, or
    ///   prefix-implied directory (including `dst == src` for an
    ///   overlay source): [`RamFsError::AlreadyExists`];
    /// * `dst`'s parent is not an existing directory (`/tmp`, a
    ///   `Mkdir` directory, or a prefix implied by an overlay
    ///   entry, exactly like [`Self::rename`]):
    ///   [`RamFsError::NotFound`], or [`RamFsError::NotDirectory`]
    ///   if the parent is a file;
    /// * the source is larger than [`MAX_WRITABLE_FILE_BYTES`]
    ///   (an embedded program, say): [`RamFsError::TooLarge`],
    ///   refused whole -- a truncated copy is never created;
    /// * no free overlay slot: [`RamFsError::Full`].
    pub fn copy(&mut self, base: RamFs, src: &[u8], dst: &[u8]) -> Result<usize, RamFsError> {
        validate_path(src)?;
        validate_path(dst)?;
        if !is_writable_path(dst) {
            return Err(RamFsError::ReadOnly);
        }
        // Resolve the source. Base and overlay path spaces are
        // disjoint (base has no `/tmp/*`, overlay holds nothing
        // else), so lookup order cannot shadow anything.
        enum Source {
            Overlay(usize),
            Base(&'static [u8]),
        }
        let (source, size) = if let Some(index) = self.find(src) {
            (Source::Overlay(index), self.entries[index].len)
        } else if let Ok(data) = base.lookup(src) {
            (Source::Base(data), data.len())
        } else if src == b"/tmp"
            || self.is_dir(src)
            || self.has_descendant(src)
            || base.files().iter().any(|file| {
                let path = file.path.as_bytes();
                path.len() > src.len() + 1 && path.starts_with(src) && path[src.len()] == b'/'
            })
        {
            return Err(RamFsError::NotDirectory);
        } else {
            return Err(RamFsError::NotFound);
        };
        if self.find(dst).is_some() || self.is_dir(dst) || self.has_descendant(dst) {
            return Err(RamFsError::AlreadyExists);
        }
        let parent = &dst[..dst.iter().rposition(|b| *b == b'/').unwrap_or(0)];
        let parent_is_dir = parent == b"/tmp" || self.is_dir(parent) || self.has_descendant(parent);
        if !parent_is_dir {
            return Err(if self.find(parent).is_some() {
                RamFsError::NotDirectory
            } else {
                RamFsError::NotFound
            });
        }
        if size > MAX_WRITABLE_FILE_BYTES {
            return Err(RamFsError::TooLarge);
        }
        let Some(index) = self.entries.iter().position(|entry| !entry.present) else {
            return Err(RamFsError::Full);
        };
        let generation = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        {
            let entry = &mut self.entries[index];
            entry.present = true;
            entry.generation = generation;
            entry.path_len = dst.len();
            entry.path[..dst.len()].copy_from_slice(dst);
            entry.len = size;
        }
        match source {
            Source::Base(data) => {
                self.entries[index].data[..size].copy_from_slice(data);
            }
            Source::Overlay(src_index) => {
                // Index-to-index copy: no 8 KiB stack buffer, and
                // src != dst slot because `dst` did not exist.
                for offset in 0..size {
                    let byte = self.entries[src_index].data[offset];
                    self.entries[index].data[offset] = byte;
                }
            }
        }
        Ok(size)
    }
}

impl Default for WritableRamFs {
    fn default() -> Self {
        Self::new()
    }
}

/// Unified read view over the embedded base table plus a writable
/// overlay: what `Open`/`Stat`/`ReadDir`/`SpawnPath` and the shell
/// `ls`/`cat`/`stat`/`run` commands resolve against. The overlay
/// can only hold `/tmp/*` paths and the base table has none, so
/// lookup order can never shadow an embedded file.
#[derive(Clone, Copy)]
pub struct FsView<'a> {
    base: RamFs,
    writable: &'a WritableRamFs,
}

impl<'a> FsView<'a> {
    pub const fn new(base: RamFs, writable: &'a WritableRamFs) -> Self {
        Self { base, writable }
    }

    pub fn base(&self) -> RamFs {
        self.base
    }

    pub fn file_count(&self) -> usize {
        self.base.file_count() + self.writable.file_count()
    }

    pub fn total_bytes(&self) -> usize {
        self.base.total_bytes() + self.writable.total_bytes()
    }

    /// Resolve `path` to the store an open descriptor should hold.
    pub fn lookup_ref(&self, path: &[u8]) -> Result<FileRef, RamFsError> {
        validate_path(path)?;
        if let Ok((index, _)) = self.base.lookup_index(path) {
            return Ok(FileRef::Base(index));
        }
        if let Some((index, generation, _)) = self.writable.lookup(path) {
            return Ok(FileRef::Writable(index, generation));
        }
        Err(RamFsError::NotFound)
    }

    /// Exact-match contents lookup (base or overlay).
    pub fn lookup(&self, path: &[u8]) -> Result<&[u8], RamFsError> {
        validate_path(path)?;
        if let Ok(data) = self.base.lookup(path) {
            return Ok(data);
        }
        if let Some((_, _, data)) = self.writable.lookup(path) {
            return Ok(data);
        }
        Err(RamFsError::NotFound)
    }

    /// Current size of an open descriptor's file (what `Seek` with
    /// whence END measures from). A stale writable generation is
    /// [`RamFsError::NotFound`], exactly like a stale read.
    pub fn size_ref(&self, file: FileRef) -> Result<usize, RamFsError> {
        match file {
            FileRef::Base(index) => self
                .base
                .file_data(index)
                .map(|data| data.len())
                .ok_or(RamFsError::NotFound),
            FileRef::Writable(index, generation) => self
                .writable
                .file_data(index, generation)
                .map(|data| data.len())
                .ok_or(RamFsError::NotFound),
        }
    }

    /// Read from an open descriptor's file at `offset`.
    pub fn read_ref(
        &self,
        file: FileRef,
        offset: usize,
        out: &mut [u8],
    ) -> Result<usize, RamFsError> {
        match file {
            FileRef::Base(index) => self.base.read_at(index, offset, out),
            FileRef::Writable(index, generation) => {
                self.writable.read_at(index, generation, offset, out)
            }
        }
    }

    /// The `index`-th file in listing order (base table order, then
    /// overlay slot order), or `None` past the end.
    pub fn entry_at(&self, index: usize) -> Option<EntryInfo> {
        if let Some(file) = self.base.files().get(index) {
            let mut info = EntryInfo {
                path: [0; MAX_PATH_LEN],
                path_len: file.path.len(),
                size: file.data.len(),
                writable: false,
            };
            info.path[..file.path.len()].copy_from_slice(file.path.as_bytes());
            return Some(info);
        }
        let mut remaining = index - self.base.file_count();
        for entry in self.writable.entries.iter().filter(|entry| entry.present) {
            if remaining == 0 {
                let mut info = EntryInfo {
                    path: [0; MAX_PATH_LEN],
                    path_len: entry.path_len,
                    size: entry.len,
                    writable: true,
                };
                info.path[..entry.path_len].copy_from_slice(entry.path());
                return Some(info);
            }
            remaining -= 1;
        }
        None
    }

    /// Immediate children of directory `dir`, deduplicated (several
    /// files under `/bin/` yield one `bin` entry at the root), in
    /// base-then-overlay order with `tmp` always present at the
    /// root. Returns the child count; `out` holds the first
    /// `out.len()` of them.
    fn children(&self, dir: &[u8], out: &mut [DirEntry]) -> usize {
        let mut count = 0usize;
        let mut push =
            |name: &[u8], size: usize, kind: FileKind, writable: bool, count: &mut usize| {
                if out[..(*count).min(out.len())]
                    .iter()
                    .any(|entry| entry.name() == name)
                {
                    return;
                }
                if *count < out.len() {
                    let mut entry = DirEntry {
                        name: [0; MAX_PATH_LEN],
                        name_len: name.len(),
                        size,
                        kind,
                        writable,
                    };
                    entry.name[..name.len()].copy_from_slice(name);
                    out[*count] = entry;
                }
                *count += 1;
            };
        // Every file path in the unified listing.
        let mut index = 0usize;
        while let Some(info) = self.entry_at(index) {
            index += 1;
            let path = info.path();
            // Remainder of `path` below `dir`: for "/" the whole
            // path minus the leading slash, else path must start
            // with dir + "/".
            let rest = if dir == b"/" {
                &path[1..]
            } else if path.len() > dir.len() + 1 && path.starts_with(dir) && path[dir.len()] == b'/'
            {
                &path[dir.len() + 1..]
            } else {
                continue;
            };
            match rest.iter().position(|byte| *byte == b'/') {
                // Deeper path: the first component is a directory.
                Some(slash) => push(&rest[..slash], 0, FileKind::Directory, false, &mut count),
                None => push(rest, info.size, FileKind::File, info.writable, &mut count),
            }
        }
        // Mkdir-created directories are real children even while
        // empty (deduplicated against file-implied prefixes above).
        for entry in self.writable.dirs.iter().filter(|entry| entry.present) {
            let path = entry.path();
            let rest = if dir == b"/" {
                &path[1..]
            } else if path.len() > dir.len() + 1 && path.starts_with(dir) && path[dir.len()] == b'/'
            {
                &path[dir.len() + 1..]
            } else {
                continue;
            };
            match rest.iter().position(|byte| *byte == b'/') {
                Some(slash) => push(&rest[..slash], 0, FileKind::Directory, true, &mut count),
                None => push(rest, 0, FileKind::Directory, true, &mut count),
            }
        }
        if dir == b"/" {
            // The writable area exists even while empty.
            push(b"tmp", 0, FileKind::Directory, true, &mut count);
        }
        count
    }

    fn is_directory(&self, path: &[u8]) -> bool {
        if path == b"/" || path == b"/tmp" || self.writable.is_dir(path) {
            return true;
        }
        // Prefix-derived: some file lives below path + "/".
        let mut index = 0usize;
        while let Some(info) = self.entry_at(index) {
            index += 1;
            let file = info.path();
            if file.len() > path.len() + 1 && file.starts_with(path) && file[path.len()] == b'/' {
                return true;
            }
        }
        false
    }

    /// Metadata for `path`: a regular file (base or overlay), a
    /// prefix-derived directory, `/tmp`, or `/`. Unknown paths are
    /// [`RamFsError::NotFound`]; traversal/malformed paths are
    /// [`RamFsError::InvalidPath`], never normalized.
    pub fn stat(&self, path: &[u8]) -> Result<FileStat, RamFsError> {
        validate_dir_path(path)?;
        if path != b"/" {
            if let Ok(data) = self.base.lookup(path) {
                return Ok(FileStat {
                    size: data.len(),
                    kind: FileKind::File,
                    writable: false,
                    children: 0,
                });
            }
            if let Some((_, _, data)) = self.writable.lookup(path) {
                return Ok(FileStat {
                    size: data.len(),
                    kind: FileKind::File,
                    writable: true,
                    children: 0,
                });
            }
        }
        if self.is_directory(path) {
            let mut scratch = [DirEntry {
                name: [0; MAX_PATH_LEN],
                name_len: 0,
                size: 0,
                kind: FileKind::File,
                writable: false,
            };
                MAX_FILES + MAX_WRITABLE_FILES + MAX_WRITABLE_DIRS + 1];
            let children = self.children(path, &mut scratch);
            return Ok(FileStat {
                size: 0,
                kind: FileKind::Directory,
                writable: path == b"/tmp" || self.writable.is_dir(path),
                children,
            });
        }
        Err(RamFsError::NotFound)
    }

    /// The `index`-th immediate child of directory `dir`.
    /// Past-the-end is [`RamFsError::NotFound`] (the EOF signal);
    /// a regular file as `dir` is [`RamFsError::NotDirectory`]; an
    /// unknown directory is [`RamFsError::NotFound`].
    pub fn readdir(&self, dir: &[u8], index: usize) -> Result<DirEntry, RamFsError> {
        validate_dir_path(dir)?;
        if dir != b"/" && self.lookup(dir).is_ok() {
            return Err(RamFsError::NotDirectory);
        }
        if !self.is_directory(dir) {
            return Err(RamFsError::NotFound);
        }
        let mut entries = [DirEntry {
            name: [0; MAX_PATH_LEN],
            name_len: 0,
            size: 0,
            kind: FileKind::File,
            writable: false,
        }; MAX_FILES + MAX_WRITABLE_FILES + MAX_WRITABLE_DIRS + 1];
        let count = self.children(dir, &mut entries);
        if index >= count || index >= entries.len() {
            return Err(RamFsError::NotFound);
        }
        Ok(entries[index])
    }
}

/// The one global writable overlay the syscalls and shell share.
struct WritableCell(core::cell::UnsafeCell<WritableRamFs>);

// SAFETY: single-CPU kernel. Every access runs with interrupts
// masked (syscall entry FMASK, shell/console under
// `preemptive::interrupt_free`, shell `run` build under
// `interrupt_free`), so no two accessors can overlap; host tests
// exercise `WritableRamFs` directly instead of this global.
unsafe impl Sync for WritableCell {}

static GLOBAL_WRITABLE: WritableCell =
    WritableCell(core::cell::UnsafeCell::new(WritableRamFs::new()));
static EMPTY_WRITABLE: WritableRamFs = WritableRamFs::new();

/// Mutate the global overlay. The caller must guarantee no
/// concurrent access (interrupts masked on the single CPU, as
/// every bare-metal caller does).
pub fn with_global_writable<R>(f: impl FnOnce(&mut WritableRamFs) -> R) -> R {
    // SAFETY: see the caller contract above; GLOBAL_WRITABLE is
    // only ever touched through here and `global_view`.
    f(unsafe { &mut *GLOBAL_WRITABLE.0.get() })
}

/// Read view over the boot base table plus the global overlay.
/// Same caller contract as [`with_global_writable`]: the returned
/// view must only be read while no mutation can interleave
/// (interrupts masked on the single CPU).
pub fn global_view() -> FsView<'static> {
    // SAFETY: see the caller contract above.
    FsView::new(BOOT_RAMFS, unsafe { &*GLOBAL_WRITABLE.0.get() })
}

/// View over the boot base table with an empty overlay (shell
/// empty snapshot, host tests).
pub const fn boot_view() -> FsView<'static> {
    FsView::new(BOOT_RAMFS, &EMPTY_WRITABLE)
}

/// The boot filesystem. `/bin/*` are the real ELF64 user programs
/// assembled from `kernel/user/*/` by `kernel/build.rs` and embedded
/// (the same bytes the loader runs); `/etc/*` and `/docs/*` are
/// text files programs read through the `Read` syscall. The exact
/// `/etc/motd` and `/etc/awe-release` contents are verified byte
/// for byte by the file-reader program at boot.
static BOOT_FILES: &[RamFile] = &[
    RamFile::new("/bin/hello-elf", include_bytes!(env!("AWE_HELLO_ELF_PATH"))),
    RamFile::new(
        "/bin/spawn-parent",
        include_bytes!(env!("AWE_SPAWN_PARENT_ELF_PATH")),
    ),
    RamFile::new(
        "/bin/spawn-child",
        include_bytes!(env!("AWE_SPAWN_CHILD_ELF_PATH")),
    ),
    RamFile::new(
        "/bin/file-reader",
        include_bytes!(env!("AWE_FILE_READER_ELF_PATH")),
    ),
    RamFile::new("/bin/fs-tool", include_bytes!(env!("AWE_FS_TOOL_ELF_PATH"))),
    RamFile::new(
        "/etc/motd",
        b"hello from ramfs /etc/motd via read syscall\n",
    ),
    RamFile::new("/etc/awe-release", b"NAME=Cellkernel\nVERSION=wave-11\n"),
    // Per-program capability policy; its SHA-256 is embedded in
    // the kernel (crate::cap_policy) and verified before use.
    RamFile::new("/etc/cap-policy", crate::cap_policy::CAP_POLICY_MANIFEST),
    RamFile::new(
        "/docs/readme.txt",
        b"Cellkernel ramfs: embedded read-only base plus writable /tmp.\n\
          Spawn programs by path from /bin, read files with Open/Read/Close,\n\
          create/write/truncate/unlink files under /tmp, stat/readdir any path.\n",
    ),
];

/// The filesystem mounted for the cell processes.
pub static BOOT_RAMFS: RamFs = RamFs::new(BOOT_FILES);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_table_validates_and_holds_real_programs() {
        BOOT_RAMFS
            .validate_table()
            .expect("embedded boot ramfs must satisfy every bound");
        assert_eq!(BOOT_RAMFS.file_count(), 9);
        assert!(BOOT_RAMFS.total_bytes() <= MAX_TOTAL_BYTES);
        // /bin/* are real ELF64 executables, not placeholders.
        for path in [
            "/bin/hello-elf",
            "/bin/spawn-parent",
            "/bin/spawn-child",
            "/bin/file-reader",
            "/bin/fs-tool",
        ] {
            let data = BOOT_RAMFS.lookup(path.as_bytes()).expect(path);
            assert_eq!(&data[..4], b"\x7fELF", "{path} must be an ELF image");
        }
        // Text files have the exact contents file-reader verifies.
        assert_eq!(
            BOOT_RAMFS.lookup(b"/etc/motd").unwrap(),
            b"hello from ramfs /etc/motd via read syscall\n"
        );
        assert_eq!(
            BOOT_RAMFS.lookup(b"/etc/awe-release").unwrap(),
            b"NAME=Cellkernel\nVERSION=wave-11\n"
        );
    }

    #[test]
    fn lookup_is_exact_match_and_fail_closed() {
        assert_eq!(BOOT_RAMFS.lookup(b"/etc/nope"), Err(RamFsError::NotFound));
        assert_eq!(BOOT_RAMFS.lookup(b"/bin"), Err(RamFsError::NotFound));
        // Case-sensitive, no prefix matching.
        assert_eq!(BOOT_RAMFS.lookup(b"/ETC/MOTD"), Err(RamFsError::NotFound));
        assert_eq!(BOOT_RAMFS.lookup(b"/etc/mot"), Err(RamFsError::NotFound));
        assert_eq!(BOOT_RAMFS.lookup(b"/etc/motd2"), Err(RamFsError::NotFound));
    }

    #[test]
    fn traversal_and_malformed_paths_are_refused() {
        for path in [
            &b""[..],
            b"/",
            b"etc/motd",
            b"./etc/motd",
            b"../etc/motd",
            b"/etc/../etc/motd",
            b"/../etc/motd",
            b"/etc/./motd",
            b"/etc//motd",
            b"//etc/motd",
            b"/etc/motd/",
            b"/etc\\motd",
            b"/etc/motd\x00",
            b"/etc/mo td",
            b"/etc/motd\n",
            b"/etc/\xc3\xa9",
            b"/..",
            b"/.",
        ] {
            assert_eq!(
                validate_path(path),
                Err(RamFsError::InvalidPath),
                "path={path:?}"
            );
            assert_eq!(
                BOOT_RAMFS.lookup(path),
                Err(RamFsError::InvalidPath),
                "lookup path={path:?}"
            );
        }
        // Length bound: exactly MAX_PATH_LEN is well-formed (then
        // simply not found), one more byte is invalid.
        let mut longest = [b'a'; MAX_PATH_LEN];
        longest[0] = b'/';
        assert_eq!(validate_path(&longest), Ok(()));
        assert_eq!(BOOT_RAMFS.lookup(&longest), Err(RamFsError::NotFound));
        let mut too_long = [b'a'; MAX_PATH_LEN + 1];
        too_long[0] = b'/';
        assert_eq!(validate_path(&too_long), Err(RamFsError::InvalidPath));
        // Dots inside a component are fine (readme.txt, awe-release).
        assert_eq!(validate_path(b"/docs/readme.txt"), Ok(()));
        assert_eq!(validate_path(b"/etc/awe-release"), Ok(()));
        assert_eq!(validate_path(b"/a_b-c.d/e"), Ok(()));
    }

    #[test]
    fn read_at_chunks_and_eof_semantics() {
        let (index, data) = BOOT_RAMFS.lookup_index(b"/etc/motd").unwrap();
        assert_eq!(data.len(), 44);
        let mut buf = [0u8; 16];
        assert_eq!(BOOT_RAMFS.read_at(index, 0, &mut buf), Ok(16));
        assert_eq!(&buf, b"hello from ramfs");
        // Short final chunk: request more than remains.
        let mut tail = [0u8; 64];
        assert_eq!(BOOT_RAMFS.read_at(index, 16, &mut tail), Ok(28));
        assert_eq!(&tail[..28], b" /etc/motd via read syscall\n");
        // EOF: offset at/past end returns 0, repeatedly.
        assert_eq!(BOOT_RAMFS.read_at(index, 44, &mut tail), Ok(0));
        assert_eq!(BOOT_RAMFS.read_at(index, 45, &mut tail), Ok(0));
        assert_eq!(BOOT_RAMFS.read_at(index, usize::MAX, &mut tail), Ok(0));
        // Zero-length out copies nothing (and is not EOF).
        assert_eq!(BOOT_RAMFS.read_at(index, 0, &mut []), Ok(0));
        // Stale index fails closed.
        assert_eq!(
            BOOT_RAMFS.read_at(usize::MAX, 0, &mut tail),
            Err(RamFsError::NotFound)
        );
        assert_eq!(BOOT_RAMFS.file_data(usize::MAX), None);
    }

    #[test]
    fn table_validation_enforces_bounds() {
        static DUP: &[RamFile] = &[
            RamFile::new("/etc/motd", b"a"),
            RamFile::new("/etc/motd", b"b"),
        ];
        assert_eq!(
            RamFs::new(DUP).validate_table(),
            Err(RamFsError::InvalidTable)
        );
        static BAD_PATH: &[RamFile] = &[RamFile::new("../escape", b"a")];
        assert_eq!(
            RamFs::new(BAD_PATH).validate_table(),
            Err(RamFsError::InvalidTable)
        );
        static EMPTY: &[RamFile] = &[];
        assert_eq!(
            RamFs::new(EMPTY).validate_table(),
            Err(RamFsError::InvalidTable)
        );
        // One file over the per-file bound.
        static BIG: [u8; MAX_FILE_BYTES + 1] = [0; MAX_FILE_BYTES + 1];
        static OVERSIZE: &[RamFile] = &[RamFile::new("/big", &BIG)];
        assert_eq!(
            RamFs::new(OVERSIZE).validate_table(),
            Err(RamFsError::InvalidTable)
        );
        // Too many files (each individually fine).
        static MANY: &[RamFile] = &[
            RamFile::new("/f0", b""),
            RamFile::new("/f1", b""),
            RamFile::new("/f2", b""),
            RamFile::new("/f3", b""),
            RamFile::new("/f4", b""),
            RamFile::new("/f5", b""),
            RamFile::new("/f6", b""),
            RamFile::new("/f7", b""),
            RamFile::new("/f8", b""),
            RamFile::new("/f9", b""),
            RamFile::new("/f10", b""),
            RamFile::new("/f11", b""),
            RamFile::new("/f12", b""),
            RamFile::new("/f13", b""),
            RamFile::new("/f14", b""),
            RamFile::new("/f15", b""),
            RamFile::new("/f16", b""),
        ];
        assert_eq!(MANY.len(), MAX_FILES + 1);
        assert_eq!(
            RamFs::new(MANY).validate_table(),
            Err(RamFsError::InvalidTable)
        );
        // Total-size bound: five max-size files exceed the total cap
        // even though each file and the count are within bounds.
        static CHUNK: [u8; MAX_FILE_BYTES] = [0; MAX_FILE_BYTES];
        static TOTAL: &[RamFile] = &[
            RamFile::new("/t0", &CHUNK),
            RamFile::new("/t1", &CHUNK),
            RamFile::new("/t2", &CHUNK),
            RamFile::new("/t3", &CHUNK),
            RamFile::new("/t4", &CHUNK),
        ];
        assert_eq!(
            RamFs::new(TOTAL).validate_table(),
            Err(RamFsError::InvalidTable)
        );
        // A small well-formed table validates (empty file included).
        static OK: &[RamFile] = &[RamFile::new("/a", b"hi"), RamFile::new("/b/c", b"")];
        let fs = RamFs::new(OK);
        assert_eq!(fs.validate_table(), Ok(()));
        assert_eq!(fs.lookup(b"/b/c"), Ok(&b""[..]));
    }

    #[test]
    fn writable_overlay_create_write_read_truncate_unlink() {
        let mut overlay = WritableRamFs::new();
        // Create + write + read back through the descriptor ref.
        let (index, generation) = overlay.create(b"/tmp/note.txt").unwrap();
        assert_eq!(
            overlay.write_at(index, generation, 0, b"hello tmp\n"),
            Ok(10)
        );
        assert_eq!(overlay.lookup(b"/tmp/note.txt").unwrap().2, b"hello tmp\n");
        let mut buf = [0u8; 16];
        assert_eq!(overlay.read_at(index, generation, 6, &mut buf), Ok(4));
        assert_eq!(&buf[..4], b"tmp\n");
        // Overwrite in place and extend with a zero-filled gap.
        assert_eq!(overlay.write_at(index, generation, 0, b"HELLO"), Ok(5));
        assert_eq!(overlay.write_at(index, generation, 12, b"!"), Ok(1));
        assert_eq!(
            overlay.lookup(b"/tmp/note.txt").unwrap().2,
            b"HELLO tmp\n\0\0!"
        );
        // Truncate down, then grow back zero-filled.
        overlay.truncate(index, generation, 5).unwrap();
        assert_eq!(overlay.lookup(b"/tmp/note.txt").unwrap().2, b"HELLO");
        overlay.truncate(index, generation, 8).unwrap();
        assert_eq!(overlay.lookup(b"/tmp/note.txt").unwrap().2, b"HELLO\0\0\0");
        // Re-create truncates to empty, same slot and generation.
        let (index2, generation2) = overlay.create(b"/tmp/note.txt").unwrap();
        assert_eq!((index2, generation2), (index, generation));
        assert_eq!(overlay.lookup(b"/tmp/note.txt").unwrap().2, b"");
        // Unlink removes the name; the stale descriptor fails closed
        // even after the slot is reused by a new file.
        overlay.write_at(index, generation, 0, b"data").unwrap();
        overlay.unlink(b"/tmp/note.txt").unwrap();
        assert_eq!(overlay.lookup(b"/tmp/note.txt"), None);
        assert_eq!(
            overlay.read_at(index, generation, 0, &mut buf),
            Err(RamFsError::NotFound)
        );
        let (index3, generation3) = overlay.create(b"/tmp/other.txt").unwrap();
        assert_eq!(index3, index, "slot is reused");
        assert_ne!(generation3, generation, "generation is not reused");
        assert_eq!(
            overlay.write_at(index, generation, 0, b"stale"),
            Err(RamFsError::NotFound)
        );
        assert_eq!(overlay.lookup(b"/tmp/other.txt").unwrap().2, b"");
        assert_eq!(overlay.file_count(), 1);
    }

    #[test]
    fn writable_overlay_fails_closed_outside_tmp_and_past_bounds() {
        let mut overlay = WritableRamFs::new();
        // Base paths and anything outside /tmp/ are read-only:
        // a program can never replace /bin/* or /etc/*.
        for path in [
            &b"/bin/hello-elf"[..],
            b"/etc/motd",
            b"/etc/new",
            b"/tmp",
            b"/tmpfile",
            b"/home/note.txt",
        ] {
            assert_eq!(overlay.create(path), Err(RamFsError::ReadOnly), "{path:?}");
            assert_eq!(overlay.unlink(path), Err(RamFsError::ReadOnly), "{path:?}");
        }
        // Traversal/malformed paths are invalid, never normalized.
        for path in [&b"/tmp/../etc/motd"[..], b"/tmp//x", b"tmp/x", b"/tmp/x/"] {
            assert_eq!(
                overlay.create(path),
                Err(RamFsError::InvalidPath),
                "{path:?}"
            );
        }
        assert_eq!(overlay.unlink(b"/tmp/nope"), Err(RamFsError::NotFound));
        // Per-file cap: a write past it is refused whole, unchanged.
        let (index, generation) = overlay.create(b"/tmp/big").unwrap();
        let chunk = [b'x'; 256];
        let mut offset = 0;
        while offset < MAX_WRITABLE_FILE_BYTES {
            assert_eq!(overlay.write_at(index, generation, offset, &chunk), Ok(256));
            offset += 256;
        }
        assert_eq!(
            overlay.write_at(index, generation, offset, b"!"),
            Err(RamFsError::TooLarge)
        );
        assert_eq!(
            overlay.lookup(b"/tmp/big").unwrap().2.len(),
            MAX_WRITABLE_FILE_BYTES
        );
        assert_eq!(
            overlay.truncate(index, generation, MAX_WRITABLE_FILE_BYTES + 1),
            Err(RamFsError::TooLarge)
        );
        assert_eq!(
            overlay.write_at(index, generation, usize::MAX, b"!"),
            Err(RamFsError::TooLarge)
        );
        // Slot cap: fill every slot, the next create is Full, and
        // unlinking frees a slot again.
        let mut overlay = WritableRamFs::new();
        for n in 0..MAX_WRITABLE_FILES {
            let mut path = *b"/tmp/f0";
            path[6] = b'0' + n as u8;
            overlay.create(&path).unwrap();
        }
        assert_eq!(overlay.create(b"/tmp/one-more"), Err(RamFsError::Full));
        overlay.unlink(b"/tmp/f0").unwrap();
        assert!(overlay.create(b"/tmp/one-more").is_ok());
    }

    #[test]
    fn stat_and_readdir_over_unified_view() {
        let mut overlay = WritableRamFs::new();
        let (index, generation) = overlay.create(b"/tmp/note.txt").unwrap();
        overlay
            .write_at(index, generation, 0, b"hello tmp\n")
            .unwrap();
        let view = FsView::new(BOOT_RAMFS, &overlay);

        // Files: base read-only, overlay writable.
        assert_eq!(
            view.stat(b"/etc/motd"),
            Ok(FileStat {
                size: 44,
                kind: FileKind::File,
                writable: false,
                children: 0
            })
        );
        assert_eq!(
            view.stat(b"/tmp/note.txt"),
            Ok(FileStat {
                size: 10,
                kind: FileKind::File,
                writable: true,
                children: 0
            })
        );
        // Directories are prefix-derived; /tmp exists and is the
        // writable area; root lists bin/docs/etc/tmp deduplicated.
        let root = view.stat(b"/").unwrap();
        assert_eq!(root.kind, FileKind::Directory);
        assert_eq!(root.children, 4);
        assert_eq!(view.stat(b"/bin").unwrap().children, 5);
        assert_eq!(view.stat(b"/etc").unwrap().children, 3);
        let tmp = view.stat(b"/tmp").unwrap();
        assert_eq!(tmp.kind, FileKind::Directory);
        assert!(tmp.writable);
        assert_eq!(tmp.children, 1);
        // Unknown / traversal fail closed.
        assert_eq!(view.stat(b"/nope"), Err(RamFsError::NotFound));
        assert_eq!(view.stat(b"/etc/nope"), Err(RamFsError::NotFound));
        assert_eq!(view.stat(b"/etc/../etc/motd"), Err(RamFsError::InvalidPath));
        assert_eq!(view.stat(b"etc/motd"), Err(RamFsError::InvalidPath));

        // Readdir: root children, /bin programs, /tmp overlay file.
        let mut root_names = [[0u8; 16]; 4];
        for (index, slot) in root_names.iter_mut().enumerate() {
            let entry = view.readdir(b"/", index).unwrap();
            assert_eq!(entry.kind, FileKind::Directory);
            slot[..entry.name().len()].copy_from_slice(entry.name());
        }
        assert_eq!(&root_names[0][..3], b"bin");
        assert_eq!(&root_names[3][..3], b"tmp");
        assert_eq!(view.readdir(b"/", 4), Err(RamFsError::NotFound));
        let first_bin = view.readdir(b"/bin", 0).unwrap();
        assert_eq!(first_bin.name(), b"hello-elf");
        assert_eq!(first_bin.kind, FileKind::File);
        assert!(!first_bin.writable);
        assert!(first_bin.size > 0);
        let tmp_entry = view.readdir(b"/tmp", 0).unwrap();
        assert_eq!(tmp_entry.name(), b"note.txt");
        assert_eq!(tmp_entry.size, 10);
        assert!(tmp_entry.writable);
        assert_eq!(view.readdir(b"/tmp", 1), Err(RamFsError::NotFound));
        // A file is not a directory; unknown dirs fail closed.
        assert_eq!(view.readdir(b"/etc/motd", 0), Err(RamFsError::NotDirectory));
        assert_eq!(view.readdir(b"/nope", 0), Err(RamFsError::NotFound));
        assert_eq!(
            view.readdir(b"/bin/../etc", 0),
            Err(RamFsError::InvalidPath)
        );

        // Unified lookup/listing sees both stores, overlay included.
        assert_eq!(view.lookup(b"/tmp/note.txt"), Ok(&b"hello tmp\n"[..]));
        assert_eq!(view.file_count(), 10);
        let last = view.entry_at(9).unwrap();
        assert_eq!(last.path(), b"/tmp/note.txt");
        assert!(last.writable);
        assert_eq!(view.entry_at(10), None);
        // Empty overlay: /tmp still stats/readdirs as an empty dir.
        let empty = boot_view();
        assert_eq!(empty.stat(b"/tmp").unwrap().children, 0);
        assert_eq!(empty.readdir(b"/tmp", 0), Err(RamFsError::NotFound));
        assert_eq!(empty.file_count(), 9);
    }

    #[test]
    fn seek_offset_set_cur_end_and_fail_closed() {
        // SET / CUR / END happy paths, incl. past-EOF up to the cap.
        assert_eq!(seek_offset(10, 26, 0, 0), Ok(0));
        assert_eq!(seek_offset(10, 26, 5, 0), Ok(5));
        assert_eq!(seek_offset(10, 26, -4, 1), Ok(6));
        assert_eq!(seek_offset(10, 26, 0, 1), Ok(10));
        assert_eq!(seek_offset(10, 26, -26, 2), Ok(0));
        assert_eq!(seek_offset(10, 26, 0, 2), Ok(26));
        assert_eq!(
            seek_offset(0, 26, MAX_FILE_BYTES as i64, 0),
            Ok(MAX_FILE_BYTES)
        );
        // Before 0, past the cap, unknown whence, extreme deltas.
        for (current, size, delta, whence) in [
            (10, 26, -1, 0),
            (10, 26, -11, 1),
            (10, 26, -27, 2),
            (0, 26, MAX_FILE_BYTES as i64 + 1, 0),
            (10, 26, 0, 3),
            (10, 26, i64::MAX, 1),
            (10, 26, i64::MIN, 2),
        ] {
            assert_eq!(
                seek_offset(current, size, delta, whence),
                Err(RamFsError::InvalidSeek),
                "current={current} size={size} delta={delta} whence={whence}"
            );
        }
    }

    #[test]
    fn size_ref_tracks_writable_and_rejects_stale() {
        let mut overlay = WritableRamFs::new();
        let (index, generation) = overlay.create(b"/tmp/seek.txt").unwrap();
        overlay.write_at(index, generation, 0, b"abcdef").unwrap();
        let view = FsView::new(BOOT_RAMFS, &overlay);
        assert_eq!(view.size_ref(FileRef::Writable(index, generation)), Ok(6));
        let motd = view.lookup_ref(b"/etc/motd").unwrap();
        assert_eq!(view.size_ref(motd), Ok(44));
        assert_eq!(
            view.size_ref(FileRef::Writable(index, generation + 1)),
            Err(RamFsError::NotFound)
        );
        assert_eq!(view.size_ref(FileRef::Base(999)), Err(RamFsError::NotFound));
    }

    #[test]
    fn create_new_never_truncates_and_fails_closed() {
        let mut overlay = WritableRamFs::new();
        // Creates a real empty file, visible to lookup.
        overlay.create_new(b"/tmp/fresh.txt").unwrap();
        let (_, _, data) = overlay.lookup(b"/tmp/fresh.txt").unwrap();
        assert!(data.is_empty());
        // Existing file with contents: refused, bytes unchanged
        // (the Create syscall would have truncated it).
        let (index, generation) = overlay.create(b"/tmp/note.txt").unwrap();
        overlay.write_at(index, generation, 0, b"keep me").unwrap();
        assert_eq!(
            overlay.create_new(b"/tmp/note.txt"),
            Err(RamFsError::AlreadyExists)
        );
        let (_, _, data) = overlay.lookup(b"/tmp/note.txt").unwrap();
        assert_eq!(data, b"keep me");
        // A Mkdir directory and a prefix-implied directory are
        // likewise already there.
        overlay.mkdir(b"/tmp/work").unwrap();
        assert_eq!(
            overlay.create_new(b"/tmp/work"),
            Err(RamFsError::AlreadyExists)
        );
        overlay.create(b"/tmp/implied/x.txt").unwrap();
        assert_eq!(
            overlay.create_new(b"/tmp/implied"),
            Err(RamFsError::AlreadyExists)
        );
        // Outside /tmp/ and malformed paths fail closed, and a
        // full overlay reports Full without disturbing entries.
        assert_eq!(overlay.create_new(b"/etc/motd"), Err(RamFsError::ReadOnly));
        assert_eq!(
            overlay.create_new(b"/tmp/../etc/x"),
            Err(RamFsError::InvalidPath)
        );
        for n in 0..MAX_WRITABLE_FILES {
            let mut path = *b"/tmp/f0";
            path[6] = b'0' + n as u8;
            let _ = overlay.create_new(&path);
        }
        assert_eq!(overlay.create_new(b"/tmp/one-more"), Err(RamFsError::Full));
        // After an unlink the path can be created again.
        overlay.unlink(b"/tmp/fresh.txt").unwrap();
        overlay.create_new(b"/tmp/fresh.txt").unwrap();
    }

    #[test]
    fn copy_duplicates_base_and_overlay_files_and_fails_closed() {
        let mut overlay = WritableRamFs::new();
        // Base -> overlay: exact bytes, byte count returned, and
        // the copy is a real writable file in the unified view.
        let copied = overlay
            .copy(BOOT_RAMFS, b"/etc/motd", b"/tmp/motd-copy.txt")
            .unwrap();
        assert_eq!(copied, 44);
        let (_, _, data) = overlay.lookup(b"/tmp/motd-copy.txt").unwrap();
        assert_eq!(data, b"hello from ramfs /etc/motd via read syscall\n");
        let view = FsView::new(BOOT_RAMFS, &overlay);
        let stat = view.stat(b"/tmp/motd-copy.txt").unwrap();
        assert_eq!(stat.size, 44);
        assert_eq!(stat.kind, FileKind::File);
        assert!(stat.writable);
        // Overlay -> overlay: source unchanged, independent copy
        // (rewriting the copy does not touch the source).
        let (index, generation) = overlay.create(b"/tmp/note.txt").unwrap();
        overlay.write_at(index, generation, 0, b"keep me").unwrap();
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/tmp/note.txt", b"/tmp/note-copy.txt"),
            Ok(7)
        );
        let (copy_index, copy_generation, _) = overlay.lookup(b"/tmp/note-copy.txt").unwrap();
        overlay
            .write_at(copy_index, copy_generation, 0, b"changed")
            .unwrap();
        let (_, _, data) = overlay.lookup(b"/tmp/note.txt").unwrap();
        assert_eq!(data, b"keep me");
        // Never overwrites: existing file, src == dst, a Mkdir
        // directory, and a prefix-implied directory all refuse
        // and leave the destination byte-for-byte unchanged.
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/motd", b"/tmp/note.txt"),
            Err(RamFsError::AlreadyExists)
        );
        let (_, _, data) = overlay.lookup(b"/tmp/note.txt").unwrap();
        assert_eq!(data, b"keep me");
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/tmp/note.txt", b"/tmp/note.txt"),
            Err(RamFsError::AlreadyExists)
        );
        overlay.mkdir(b"/tmp/work").unwrap();
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/motd", b"/tmp/work"),
            Err(RamFsError::AlreadyExists)
        );
        overlay.create(b"/tmp/implied/x.txt").unwrap();
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/motd", b"/tmp/implied"),
            Err(RamFsError::AlreadyExists)
        );
        // Copying into a Mkdir directory works (parent exists).
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/awe-release", b"/tmp/work/release"),
            Ok(32)
        );
        // Refusals change nothing: missing source, directory
        // sources (base prefix, /tmp, Mkdir, prefix-implied),
        // protected destination, missing/file destination
        // parent, traversal on either side.
        let before = overlay.file_count();
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/tmp/missing", b"/tmp/x"),
            Err(RamFsError::NotFound)
        );
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/no/such", b"/tmp/x"),
            Err(RamFsError::NotFound)
        );
        for src in [&b"/etc"[..], b"/tmp", b"/tmp/work", b"/tmp/implied"] {
            assert_eq!(
                overlay.copy(BOOT_RAMFS, src, b"/tmp/x"),
                Err(RamFsError::NotDirectory),
                "src={src:?}"
            );
        }
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/tmp/note.txt", b"/etc/x"),
            Err(RamFsError::ReadOnly)
        );
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/motd", b"/etc/motd"),
            Err(RamFsError::ReadOnly)
        );
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/motd", b"/tmp/nope/x"),
            Err(RamFsError::NotFound)
        );
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/motd", b"/tmp/note.txt/x"),
            Err(RamFsError::NotDirectory)
        );
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/../etc/motd", b"/tmp/x"),
            Err(RamFsError::InvalidPath)
        );
        assert_eq!(
            overlay.copy(BOOT_RAMFS, b"/etc/motd", b"/tmp/../etc/x"),
            Err(RamFsError::InvalidPath)
        );
        assert_eq!(overlay.file_count(), before, "refusals changed nothing");
        assert!(overlay.lookup(b"/tmp/x").is_none());
        // A source past the per-file overlay cap is refused
        // whole: no truncated copy is created.
        static BIG: [u8; MAX_WRITABLE_FILE_BYTES + 1] = [0x61; MAX_WRITABLE_FILE_BYTES + 1];
        static BIG_FILES: &[RamFile] = &[RamFile::new("/big.bin", &BIG)];
        let big_base = RamFs::new(BIG_FILES);
        assert_eq!(
            overlay.copy(big_base, b"/big.bin", b"/tmp/big-copy"),
            Err(RamFsError::TooLarge)
        );
        assert!(overlay.lookup(b"/tmp/big-copy").is_none());
        // Exactly at the cap copies fine; a full overlay then
        // reports Full without disturbing entries.
        static EXACT: [u8; MAX_WRITABLE_FILE_BYTES] = [0x62; MAX_WRITABLE_FILE_BYTES];
        static EXACT_FILES: &[RamFile] = &[RamFile::new("/exact.bin", &EXACT)];
        let exact_base = RamFs::new(EXACT_FILES);
        let mut full = WritableRamFs::new();
        assert_eq!(
            full.copy(exact_base, b"/exact.bin", b"/tmp/exact-copy"),
            Ok(MAX_WRITABLE_FILE_BYTES)
        );
        let (_, _, data) = full.lookup(b"/tmp/exact-copy").unwrap();
        assert_eq!(data.len(), MAX_WRITABLE_FILE_BYTES);
        assert!(data.iter().all(|byte| *byte == 0x62));
        for n in 1..MAX_WRITABLE_FILES {
            let mut path = *b"/tmp/f0";
            path[6] = b'0' + n as u8;
            full.create_new(&path).unwrap();
        }
        assert_eq!(
            full.copy(BOOT_RAMFS, b"/etc/motd", b"/tmp/one-more"),
            Err(RamFsError::Full)
        );
        assert!(full.lookup(b"/tmp/one-more").is_none());
    }

    #[test]
    fn write_file_creates_truncates_and_fails_closed() {
        let mut overlay = WritableRamFs::new();
        // Create, then truncate-replace in place.
        assert_eq!(
            overlay.write_file(b"/tmp/note.txt", b"hello cell\n"),
            Ok(11)
        );
        let (_, generation, data) = overlay.lookup(b"/tmp/note.txt").unwrap();
        assert_eq!(data, b"hello cell\n");
        assert_eq!(overlay.write_file(b"/tmp/note.txt", b"hi\n"), Ok(3));
        let (_, generation2, data) = overlay.lookup(b"/tmp/note.txt").unwrap();
        assert_eq!(data, b"hi\n");
        assert_eq!(generation, generation2, "truncate keeps generation");
        // Empty content truncates to an empty file.
        assert_eq!(overlay.write_file(b"/tmp/note.txt", b""), Ok(0));
        assert_eq!(overlay.lookup(b"/tmp/note.txt").unwrap().2, b"");
        overlay.write_file(b"/tmp/note.txt", b"keep me").unwrap();
        // Refusals change nothing, existing file included:
        // protected paths, traversal, missing/file parent,
        // Mkdir and prefix-implied directories.
        for (path, error) in [
            (&b"/etc/motd"[..], RamFsError::ReadOnly),
            (b"/tmp", RamFsError::ReadOnly),
            (b"/tmp/../etc/x", RamFsError::InvalidPath),
            (b"tmp/x", RamFsError::InvalidPath),
            (b"/tmp/nope/x", RamFsError::NotFound),
            (b"/tmp/note.txt/x", RamFsError::NotDirectory),
        ] {
            assert_eq!(
                overlay.write_file(path, b"nope"),
                Err(error),
                "path={path:?}"
            );
        }
        overlay.mkdir(b"/tmp/work").unwrap();
        assert_eq!(
            overlay.write_file(b"/tmp/work", b"nope"),
            Err(RamFsError::AlreadyExists)
        );
        overlay.create(b"/tmp/implied/x.txt").unwrap();
        assert_eq!(
            overlay.write_file(b"/tmp/implied", b"nope"),
            Err(RamFsError::AlreadyExists)
        );
        // Writing into a Mkdir directory works (parent exists).
        assert_eq!(overlay.write_file(b"/tmp/work/inner.txt", b"in\n"), Ok(3));
        // Oversized content is refused whole: the existing file
        // is not truncated first.
        static BIG: [u8; MAX_WRITABLE_FILE_BYTES + 1] = [0x61; MAX_WRITABLE_FILE_BYTES + 1];
        assert_eq!(
            overlay.write_file(b"/tmp/note.txt", &BIG),
            Err(RamFsError::TooLarge)
        );
        assert_eq!(overlay.lookup(b"/tmp/note.txt").unwrap().2, b"keep me");
        // Exactly at the cap writes fine; a full overlay then
        // refuses a new file with Full but still truncates an
        // existing one.
        static EXACT: [u8; MAX_WRITABLE_FILE_BYTES] = [0x62; MAX_WRITABLE_FILE_BYTES];
        let mut full = WritableRamFs::new();
        assert_eq!(
            full.write_file(b"/tmp/exact", &EXACT),
            Ok(MAX_WRITABLE_FILE_BYTES)
        );
        for n in 1..MAX_WRITABLE_FILES {
            let mut path = *b"/tmp/f0";
            path[6] = b'0' + n as u8;
            full.create_new(&path).unwrap();
        }
        assert_eq!(
            full.write_file(b"/tmp/one-more", b"x"),
            Err(RamFsError::Full)
        );
        assert!(full.lookup(b"/tmp/one-more").is_none());
        assert_eq!(full.write_file(b"/tmp/exact", b"small"), Ok(5));
        assert_eq!(full.lookup(b"/tmp/exact").unwrap().2, b"small");
    }

    #[test]
    fn append_file_creates_appends_and_fails_closed() {
        let mut overlay = WritableRamFs::new();
        // Absent file is created; existing file grows in place
        // (slot/generation kept), never truncated.
        assert_eq!(
            overlay.append_file(b"/tmp/note.txt", b"hello\n"),
            Ok((6, 6))
        );
        let (_, generation, data) = overlay.lookup(b"/tmp/note.txt").unwrap();
        assert_eq!(data, b"hello\n");
        assert_eq!(
            overlay.append_file(b"/tmp/note.txt", b"cell\n"),
            Ok((5, 11))
        );
        let (_, generation2, data) = overlay.lookup(b"/tmp/note.txt").unwrap();
        assert_eq!(data, b"hello\ncell\n");
        assert_eq!(generation, generation2, "append keeps generation");
        // Empty append: existing file unchanged, absent file
        // created empty.
        assert_eq!(overlay.append_file(b"/tmp/note.txt", b""), Ok((0, 11)));
        assert_eq!(
            overlay.lookup(b"/tmp/note.txt").unwrap().2,
            b"hello\ncell\n"
        );
        assert_eq!(overlay.append_file(b"/tmp/empty.txt", b""), Ok((0, 0)));
        assert_eq!(overlay.lookup(b"/tmp/empty.txt").unwrap().2, b"");
        // Refusals change nothing and create nothing: protected
        // paths, traversal, missing/file parent, Mkdir and
        // prefix-implied directories.
        for (path, error) in [
            (&b"/etc/motd"[..], RamFsError::ReadOnly),
            (b"/tmp", RamFsError::ReadOnly),
            (b"/tmp/../etc/x", RamFsError::InvalidPath),
            (b"tmp/x", RamFsError::InvalidPath),
            (b"/tmp/nope/x", RamFsError::NotFound),
            (b"/tmp/note.txt/x", RamFsError::NotDirectory),
        ] {
            assert_eq!(
                overlay.append_file(path, b"nope"),
                Err(error),
                "path={path:?}"
            );
        }
        overlay.mkdir(b"/tmp/work").unwrap();
        assert_eq!(
            overlay.append_file(b"/tmp/work", b"nope"),
            Err(RamFsError::AlreadyExists)
        );
        overlay.create(b"/tmp/implied/x.txt").unwrap();
        assert_eq!(
            overlay.append_file(b"/tmp/implied", b"nope"),
            Err(RamFsError::AlreadyExists)
        );
        assert_eq!(
            overlay.lookup(b"/tmp/note.txt").unwrap().2,
            b"hello\ncell\n"
        );
        // Appending into a Mkdir directory works (parent exists).
        assert_eq!(
            overlay.append_file(b"/tmp/work/inner.txt", b"in\n"),
            Ok((3, 3))
        );
        assert_eq!(
            overlay.append_file(b"/tmp/work/inner.txt", b"more\n"),
            Ok((5, 8))
        );
        // Cap is on the resulting size: exactly at the cap
        // appends fine, one byte past it is refused whole with
        // the file unchanged, and oversized data alone neither
        // appends nor creates.
        static BIG: [u8; MAX_WRITABLE_FILE_BYTES + 1] = [0x61; MAX_WRITABLE_FILE_BYTES + 1];
        assert_eq!(
            overlay.append_file(b"/tmp/note.txt", &BIG),
            Err(RamFsError::TooLarge)
        );
        assert_eq!(
            overlay.append_file(b"/tmp/never.txt", &BIG),
            Err(RamFsError::TooLarge)
        );
        assert!(overlay.lookup(b"/tmp/never.txt").is_none());
        let mut capped = WritableRamFs::new();
        static NEAR: [u8; MAX_WRITABLE_FILE_BYTES - 2] = [0x62; MAX_WRITABLE_FILE_BYTES - 2];
        assert_eq!(
            capped.append_file(b"/tmp/capped", &NEAR),
            Ok((MAX_WRITABLE_FILE_BYTES - 2, MAX_WRITABLE_FILE_BYTES - 2))
        );
        assert_eq!(
            capped.append_file(b"/tmp/capped", b"xyz"),
            Err(RamFsError::TooLarge)
        );
        assert_eq!(
            capped.lookup(b"/tmp/capped").unwrap().2.len(),
            MAX_WRITABLE_FILE_BYTES - 2,
            "refused append must not partially append"
        );
        assert_eq!(
            capped.append_file(b"/tmp/capped", b"yz"),
            Ok((2, MAX_WRITABLE_FILE_BYTES))
        );
        assert_eq!(
            capped.append_file(b"/tmp/capped", b"!"),
            Err(RamFsError::TooLarge)
        );
        // A full overlay refuses appending a new file with Full
        // (creating nothing) but still appends to an existing
        // one.
        let mut full = WritableRamFs::new();
        full.append_file(b"/tmp/first", b"a").unwrap();
        for n in 1..MAX_WRITABLE_FILES {
            let mut path = *b"/tmp/f0";
            path[6] = b'0' + n as u8;
            full.create_new(&path).unwrap();
        }
        assert_eq!(
            full.append_file(b"/tmp/one-more", b"x"),
            Err(RamFsError::Full)
        );
        assert!(full.lookup(b"/tmp/one-more").is_none());
        assert_eq!(full.append_file(b"/tmp/first", b"b"), Ok((1, 2)));
        assert_eq!(full.lookup(b"/tmp/first").unwrap().2, b"ab");
    }

    #[test]
    fn mkdir_creates_real_dirs_and_fails_closed() {
        let mut overlay = WritableRamFs::new();
        overlay.mkdir(b"/tmp/work").unwrap();
        overlay.mkdir(b"/tmp/work/inner").unwrap();
        assert_eq!(overlay.dir_count(), 2);
        // Refusals change nothing.
        assert_eq!(overlay.mkdir(b"/tmp/work"), Err(RamFsError::AlreadyExists));
        assert_eq!(overlay.mkdir(b"/etc/x"), Err(RamFsError::ReadOnly));
        assert_eq!(overlay.mkdir(b"/tmp"), Err(RamFsError::ReadOnly));
        assert_eq!(overlay.mkdir(b"/tmp/nope/x"), Err(RamFsError::NotFound));
        assert_eq!(overlay.mkdir(b"/tmp/../etc"), Err(RamFsError::InvalidPath));
        let (index, generation) = overlay.create(b"/tmp/work/note.txt").unwrap();
        overlay.write_at(index, generation, 0, b"hi").unwrap();
        assert_eq!(
            overlay.mkdir(b"/tmp/work/note.txt"),
            Err(RamFsError::AlreadyExists)
        );
        assert_eq!(
            overlay.mkdir(b"/tmp/work/note.txt/sub"),
            Err(RamFsError::NotDirectory)
        );
        // A directory cannot be created-over as a file, nor unlinked.
        assert_eq!(overlay.create(b"/tmp/work"), Err(RamFsError::AlreadyExists));
        assert_eq!(overlay.unlink(b"/tmp/work"), Err(RamFsError::NotFound));
        // Empty dirs are visible: stat kind/writable/children and
        // readdir lists dir + file children exactly once.
        let view = FsView::new(BOOT_RAMFS, &overlay);
        let stat = view.stat(b"/tmp/work").unwrap();
        assert_eq!(stat.kind, FileKind::Directory);
        assert!(stat.writable);
        assert_eq!(stat.children, 2);
        let empty = view.stat(b"/tmp/work/inner").unwrap();
        assert_eq!(empty.children, 0);
        let first = view.readdir(b"/tmp/work", 0).unwrap();
        let second = view.readdir(b"/tmp/work", 1).unwrap();
        let names = [first.name(), second.name()];
        assert!(names.contains(&b"note.txt".as_slice()));
        assert!(names.contains(&b"inner".as_slice()));
        assert_eq!(view.readdir(b"/tmp/work", 2), Err(RamFsError::NotFound));
        // Bound: remaining slots fill, then Full.
        overlay.mkdir(b"/tmp/a").unwrap();
        overlay.mkdir(b"/tmp/b").unwrap();
        assert_eq!(overlay.mkdir(b"/tmp/c"), Err(RamFsError::Full));
    }

    #[test]
    fn rmdir_removes_only_empty_mkdir_dirs_and_fails_closed() {
        let mut overlay = WritableRamFs::new();
        overlay.mkdir(b"/tmp/work").unwrap();
        overlay.mkdir(b"/tmp/work/inner").unwrap();
        let (index, generation) = overlay.create(b"/tmp/work/note.txt").unwrap();
        overlay.write_at(index, generation, 0, b"hi").unwrap();
        overlay.create(b"/tmp/plain.txt").unwrap();
        // Non-empty (file child, then subdir child) refuses whole.
        assert_eq!(overlay.rmdir(b"/tmp/work"), Err(RamFsError::NotEmpty));
        overlay.unlink(b"/tmp/work/note.txt").unwrap();
        assert_eq!(overlay.rmdir(b"/tmp/work"), Err(RamFsError::NotEmpty));
        // A merely prefix-implied directory is non-empty too, and
        // a regular file is not a directory.
        overlay.create(b"/tmp/implied/x.txt").unwrap();
        assert_eq!(overlay.rmdir(b"/tmp/implied"), Err(RamFsError::NotEmpty));
        assert_eq!(
            overlay.rmdir(b"/tmp/plain.txt"),
            Err(RamFsError::NotDirectory)
        );
        // Missing, protected/built-in, and traversal paths refuse.
        assert_eq!(overlay.rmdir(b"/tmp/nope"), Err(RamFsError::NotFound));
        for path in [&b"/tmp"[..], b"/bin", b"/etc", b"/docs", b"/etc/motd"] {
            assert_eq!(overlay.rmdir(path), Err(RamFsError::ReadOnly), "{path:?}");
        }
        assert_eq!(overlay.rmdir(b"/tmp/../etc"), Err(RamFsError::InvalidPath));
        assert_eq!(overlay.dir_count(), 2, "refusals changed nothing");
        // Empty dirs remove inside-out; the path is gone from the
        // unified view and a second rmdir is NotFound.
        overlay.rmdir(b"/tmp/work/inner").unwrap();
        overlay.rmdir(b"/tmp/work").unwrap();
        assert_eq!(overlay.dir_count(), 0);
        assert_eq!(overlay.rmdir(b"/tmp/work"), Err(RamFsError::NotFound));
        let view = FsView::new(BOOT_RAMFS, &overlay);
        assert_eq!(view.stat(b"/tmp/work"), Err(RamFsError::NotFound));
        // The freed slot/path are reusable both ways.
        overlay.mkdir(b"/tmp/work").unwrap();
        overlay.rmdir(b"/tmp/work").unwrap();
        overlay.create(b"/tmp/work").unwrap();
        assert_eq!(overlay.rmdir(b"/tmp/work"), Err(RamFsError::NotDirectory));
    }

    #[test]
    fn rename_moves_files_and_dir_subtrees_and_fails_closed() {
        let mut overlay = WritableRamFs::new();
        overlay.mkdir(b"/tmp/work").unwrap();
        overlay.mkdir(b"/tmp/work/inner").unwrap();
        let (index, generation) = overlay.create(b"/tmp/work/note.txt").unwrap();
        overlay.write_at(index, generation, 0, b"hi").unwrap();
        overlay.create(b"/tmp/plain.txt").unwrap();

        // File rename, same directory: contents and the open
        // descriptor's slot/generation follow the file.
        overlay
            .rename(b"/tmp/work/note.txt", b"/tmp/work/renamed.txt")
            .unwrap();
        assert_eq!(overlay.lookup(b"/tmp/work/note.txt"), None);
        let (index2, generation2, data) = overlay.lookup(b"/tmp/work/renamed.txt").unwrap();
        assert_eq!((index2, generation2, data), (index, generation, &b"hi"[..]));
        let mut buf = [0u8; 4];
        assert_eq!(overlay.read_at(index, generation, 0, &mut buf), Ok(2));
        // Cross-directory file rename (into a Mkdir directory).
        overlay
            .rename(b"/tmp/plain.txt", b"/tmp/work/plain.txt")
            .unwrap();
        assert_eq!(overlay.lookup(b"/tmp/plain.txt"), None);
        assert!(overlay.lookup(b"/tmp/work/plain.txt").is_some());

        // Refusals change nothing: protected either side (incl.
        // /tmp itself), traversal, missing source, existing
        // destination (file/dir/implied, incl. src == dst),
        // missing/file destination parent, directory into itself.
        overlay.create(b"/tmp/implied/x.txt").unwrap();
        for (src, dst, error) in [
            (&b"/etc/motd"[..], &b"/tmp/motd"[..], RamFsError::ReadOnly),
            (b"/tmp/work/plain.txt", b"/etc/x", RamFsError::ReadOnly),
            (b"/tmp", b"/tmp/x", RamFsError::ReadOnly),
            (b"/tmp/work/plain.txt", b"/tmp", RamFsError::ReadOnly),
            (b"/bin", b"/tmp/bin", RamFsError::ReadOnly),
            (b"/tmp/../etc/motd", b"/tmp/x", RamFsError::InvalidPath),
            (
                b"/tmp/work/plain.txt",
                b"/tmp/../etc/x",
                RamFsError::InvalidPath,
            ),
            (b"/tmp/nope", b"/tmp/x", RamFsError::NotFound),
            (
                b"/tmp/work/plain.txt",
                b"/tmp/work/renamed.txt",
                RamFsError::AlreadyExists,
            ),
            (
                b"/tmp/work/plain.txt",
                b"/tmp/work",
                RamFsError::AlreadyExists,
            ),
            (
                b"/tmp/work/plain.txt",
                b"/tmp/implied",
                RamFsError::AlreadyExists,
            ),
            (
                b"/tmp/work/plain.txt",
                b"/tmp/work/plain.txt",
                RamFsError::AlreadyExists,
            ),
            (b"/tmp/work/plain.txt", b"/tmp/nope/x", RamFsError::NotFound),
            (
                b"/tmp/work/plain.txt",
                b"/tmp/work/renamed.txt/x",
                RamFsError::NotDirectory,
            ),
            (b"/tmp/work", b"/tmp/work/sub", RamFsError::InvalidPath),
            (
                b"/tmp/work",
                b"/tmp/work/inner/moved",
                RamFsError::InvalidPath,
            ),
        ] {
            assert_eq!(overlay.rename(src, dst), Err(error), "{src:?} -> {dst:?}");
        }
        assert_eq!(overlay.file_count(), 3, "refusals changed nothing");
        assert_eq!(overlay.dir_count(), 2, "refusals changed nothing");
        assert!(overlay.lookup(b"/tmp/work/plain.txt").is_some());
        assert!(overlay.is_dir(b"/tmp/work"));

        // Directory rename rewrites the whole subtree: the dir
        // object, the subdirectory, and both files.
        overlay.rename(b"/tmp/work", b"/tmp/moved").unwrap();
        assert!(!overlay.is_dir(b"/tmp/work"));
        assert!(overlay.is_dir(b"/tmp/moved"));
        assert!(overlay.is_dir(b"/tmp/moved/inner"));
        assert_eq!(overlay.lookup(b"/tmp/moved/renamed.txt").unwrap().2, b"hi");
        assert!(overlay.lookup(b"/tmp/moved/plain.txt").is_some());
        assert_eq!(overlay.lookup(b"/tmp/work/renamed.txt"), None);
        let view = FsView::new(BOOT_RAMFS, &overlay);
        assert_eq!(view.stat(b"/tmp/work"), Err(RamFsError::NotFound));
        let moved = view.stat(b"/tmp/moved").unwrap();
        assert_eq!(moved.kind, FileKind::Directory);
        assert!(moved.writable);
        assert_eq!(moved.children, 3);
        // Cross-directory directory rename into another Mkdir dir.
        overlay.mkdir(b"/tmp/dest").unwrap();
        overlay
            .rename(b"/tmp/moved/inner", b"/tmp/dest/inner")
            .unwrap();
        assert!(overlay.is_dir(b"/tmp/dest/inner"));
        assert!(!overlay.is_dir(b"/tmp/moved/inner"));

        // A merely prefix-implied directory renames by rewriting
        // its descendants; no directory object is invented.
        let dirs_before = overlay.dir_count();
        overlay
            .rename(b"/tmp/implied", b"/tmp/renamed-implied")
            .unwrap();
        assert_eq!(overlay.dir_count(), dirs_before);
        assert!(overlay.lookup(b"/tmp/renamed-implied/x.txt").is_some());
        assert_eq!(overlay.lookup(b"/tmp/implied/x.txt"), None);

        // A subtree rewrite that would push a descendant past
        // MAX_PATH_LEN refuses whole, before any mutation.
        let mut overlay = WritableRamFs::new();
        overlay.mkdir(b"/tmp/d").unwrap();
        let mut deep = [b'a'; 57];
        deep[..7].copy_from_slice(b"/tmp/d/");
        overlay.create(&deep).unwrap();
        assert_eq!(
            overlay.rename(b"/tmp/d", b"/tmp/longer-dir-name"),
            Err(RamFsError::InvalidPath)
        );
        assert!(overlay.is_dir(b"/tmp/d"));
        assert!(overlay.lookup(&deep).is_some());
        // A shorter destination that fits succeeds.
        overlay.rename(b"/tmp/d", b"/tmp/e").unwrap();
        deep[5] = b'e';
        assert!(overlay.lookup(&deep).is_some());
    }
}
