#![no_std]

//! Firmware-side kernel image loading for the AWEOS UEFI boot path.
//!
//! This module turns bytes read from the EFI System Partition into a
//! bounded kernel image candidate:
//!
//! - the kernel file is read sequentially in fixed chunks through a
//!   firmware-agnostic source trait, so the UEFI Simple File System
//!   adapter and host tests share one implementation;
//! - total image size is capped fail-closed (no unbounded allocation from
//!   firmware-controlled data);
//! - the loaded bytes are handed to the existing secure_handoff()
//!   contract, which remains the only path that produces a verified
//!   kernel payload.
//!
//! Loading bytes executes nothing. The UEFI entry keeps its empty trust
//! root fail-closed gate; this module only makes the loading stage
//! reachable and testable ahead of trust-root provisioning.

extern crate alloc;

use alloc::vec::Vec;

use crate::handoff::MIN_SIGNED_IMAGE_SIZE;

/// Reserved kernel image path on the EFI System Partition.
pub const KERNEL_IMAGE_PATH: &[u8] = b"\\EFI\\AWEOS\\KERNEL.EWI";

/// Hard cap on the kernel image the loader will load from firmware.
pub const MAX_KERNEL_IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// Sequential read chunk size.
pub const READ_CHUNK_BYTES: usize = 64 * 1024;

/// Maximum UTF-16 length of the firmware path, including the NUL.
pub const MAX_PATH_U16_UNITS: usize = 255;

/// Fail-closed firmware loading errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelLoadError {
    /// The firmware read call failed.
    ReadFailed,
    /// The file ended before any byte was returned.
    EmptyImage,
    /// The loaded image is shorter than the smallest signed image.
    TooSmall,
    /// The loaded image exceeded the loader cap.
    TooLarge,
    /// The firmware path does not fit the bounded UTF-16 buffer.
    PathTooLong,
}

/// A sequential firmware file source. A return of `Ok(0)` means end of
/// file; any firmware failure must be an error, never a silent truncation.
pub trait SequentialImageSource {
    fn read_next(&mut self, buf: &mut [u8]) -> Result<usize, KernelLoadError>;
}

/// Convert an ASCII firmware path into a NUL-terminated UTF-16 string.
pub fn utf16_path(path: &[u8]) -> Result<Vec<u16>, KernelLoadError> {
    if path.is_empty() || path.len() + 1 > MAX_PATH_U16_UNITS {
        return Err(KernelLoadError::PathTooLong);
    }
    let mut out = Vec::with_capacity(path.len() + 1);
    for &byte in path {
        if byte == 0 || byte >= 0x80 {
            return Err(KernelLoadError::PathTooLong);
        }
        out.push(u16::from(byte));
    }
    out.push(0);
    Ok(out)
}

/// Load a kernel image through the firmware source with the production cap.
pub fn load_kernel_image(
    source: &mut dyn SequentialImageSource,
) -> Result<Vec<u8>, KernelLoadError> {
    load_kernel_image_limited(source, MAX_KERNEL_IMAGE_BYTES)
}

fn load_kernel_image_limited(
    source: &mut dyn SequentialImageSource,
    max_bytes: usize,
) -> Result<Vec<u8>, KernelLoadError> {
    let mut image = Vec::new();
    loop {
        if image.len() > max_bytes {
            return Err(KernelLoadError::TooLarge);
        }
        let mut chunk = [0u8; READ_CHUNK_BYTES];
        let read = source.read_next(&mut chunk)?;
        if read > chunk.len() {
            return Err(KernelLoadError::ReadFailed);
        }
        if read == 0 {
            break;
        }
        let next_len = image
            .len()
            .checked_add(read)
            .ok_or(KernelLoadError::TooLarge)?;
        if next_len > max_bytes {
            return Err(KernelLoadError::TooLarge);
        }
        image.extend_from_slice(&chunk[..read]);
    }
    if image.is_empty() {
        return Err(KernelLoadError::EmptyImage);
    }
    if image.len() < MIN_SIGNED_IMAGE_SIZE {
        return Err(KernelLoadError::TooSmall);
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// In-memory sequential source with an optional failure injection.
    struct MemorySource {
        data: Vec<u8>,
        position: usize,
        fail_at_call: Option<usize>,
        calls: usize,
    }

    impl MemorySource {
        fn new(data: &[u8]) -> Self {
            Self {
                data: data.to_vec(),
                position: 0,
                fail_at_call: None,
                calls: 0,
            }
        }

        fn failing_at(mut self, call: usize) -> Self {
            self.fail_at_call = Some(call);
            self
        }
    }

    impl SequentialImageSource for MemorySource {
        fn read_next(&mut self, buf: &mut [u8]) -> Result<usize, KernelLoadError> {
            self.calls += 1;
            if self.fail_at_call == Some(self.calls) {
                return Err(KernelLoadError::ReadFailed);
            }
            if self.position >= self.data.len() {
                return Ok(0);
            }
            let end = (self.position + buf.len()).min(self.data.len());
            let count = end - self.position;
            buf[..count].copy_from_slice(&self.data[self.position..end]);
            self.position = end;
            Ok(count)
        }
    }

    #[test]
    fn loads_exact_bytes_across_chunk_boundaries() {
        let mut data = vec![0u8; READ_CHUNK_BYTES * 2 + 1000];
        for (index, byte) in data.iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        let mut source = MemorySource::new(&data);
        let loaded =
            load_kernel_image_limited(&mut source, MAX_KERNEL_IMAGE_BYTES).expect("must load");
        assert_eq!(loaded.len(), data.len());
        assert_eq!(loaded, data);
    }

    #[test]
    fn empty_file_is_rejected() {
        let mut source = MemorySource::new(&[]);
        assert_eq!(
            load_kernel_image(&mut source),
            Err(KernelLoadError::EmptyImage)
        );
    }

    #[test]
    fn undersized_file_is_rejected() {
        let tiny = [0u8; 100];
        let mut source = MemorySource::new(&tiny);
        assert_eq!(
            load_kernel_image(&mut source),
            Err(KernelLoadError::TooSmall)
        );
    }

    #[test]
    fn oversized_image_is_rejected() {
        let data = [0u8; 4096];
        let mut source = MemorySource::new(&data);
        assert_eq!(
            load_kernel_image_limited(&mut source, 2048),
            Err(KernelLoadError::TooLarge)
        );
    }

    #[test]
    fn exact_limit_is_accepted() {
        let data = [7u8; 2048];
        let mut source = MemorySource::new(&data);
        assert_eq!(
            load_kernel_image_limited(&mut source, 2048).map(|image| image.len()),
            Ok(2048)
        );
    }

    #[test]
    fn read_error_is_propagated_fail_closed() {
        let data = [0u8; 4096];
        let mut source = MemorySource::new(&data).failing_at(2);
        assert_eq!(
            load_kernel_image(&mut source),
            Err(KernelLoadError::ReadFailed)
        );
    }

    #[test]
    fn utf16_path_conversion_is_bounded_and_exact() {
        let path = utf16_path(KERNEL_IMAGE_PATH).expect("reserved path must convert");
        let expected: Vec<u16> = KERNEL_IMAGE_PATH
            .iter()
            .map(|&b| u16::from(b))
            .chain([0])
            .collect();
        assert_eq!(path, expected);

        assert_eq!(utf16_path(&[]), Err(KernelLoadError::PathTooLong));
        let too_long = [b'a'; MAX_PATH_U16_UNITS];
        assert_eq!(utf16_path(&too_long), Err(KernelLoadError::PathTooLong));
        let embedded_nul = b"\\EFI\\A\\0.EWI";
        assert_eq!(utf16_path(embedded_nul), Err(KernelLoadError::PathTooLong));
    }
}
