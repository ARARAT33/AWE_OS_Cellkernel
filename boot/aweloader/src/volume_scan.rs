//! Host-testable, bounded helpers for the UEFI kernel-volume scan.

/// UEFI EFI_SUCCESS status value.
pub const EFI_SUCCESS: usize = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeScanStep {
    Accept,
    KeepScanning,
}

/// The output handle is owned by the caller only when Open reports success
/// and supplies a non-null handle. An output pointer accompanying an error
/// must not be dereferenced or closed.
pub fn file_handle_is_owned_by_caller<T>(status: usize, file: *mut T) -> bool {
    status == EFI_SUCCESS && !file.is_null()
}

/// Accept only a successful open that returned an owned handle. Every other
/// result keeps the scan moving through the remaining Simple File System
/// volumes; the caller reports FILE_NOT_FOUND only after the full scan.
pub fn volume_scan_step(status: usize, handle_opened: bool) -> VolumeScanStep {
    if status == EFI_SUCCESS && handle_opened {
        VolumeScanStep::Accept
    } else {
        VolumeScanStep::KeepScanning
    }
}

/// Validate LocateHandle's returned byte count. It must be non-zero and an
/// exact multiple of the handle size; malformed counts fail closed.
pub fn parse_handle_count(actual_size: usize, handle_size: usize) -> Result<usize, &'static str> {
    if handle_size == 0 || actual_size == 0 || !actual_size.is_multiple_of(handle_size) {
        return Err("LOCATE_SIZE_INVALID");
    }
    Ok(actual_size / handle_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_open_transfers_only_a_non_null_handle() {
        assert!(!file_handle_is_owned_by_caller(
            EFI_SUCCESS,
            core::ptr::null_mut::<u8>()
        ));
        assert!(file_handle_is_owned_by_caller(
            EFI_SUCCESS,
            core::ptr::dangling_mut::<u8>()
        ));
    }

    #[test]
    fn failed_open_does_not_transfer_a_non_null_output_pointer() {
        let firmware_error = 1usize << (usize::BITS - 1) | 14;
        assert!(!file_handle_is_owned_by_caller(
            firmware_error,
            core::ptr::dangling_mut::<u8>()
        ));
    }

    #[test]
    fn volume_scan_accepts_only_success_with_owned_handle() {
        assert_eq!(volume_scan_step(EFI_SUCCESS, true), VolumeScanStep::Accept);
    }

    #[test]
    fn volume_scan_keeps_scanning_after_file_not_found() {
        let file_not_found = 1usize << (usize::BITS - 1) | 14;
        assert_eq!(
            volume_scan_step(file_not_found, false),
            VolumeScanStep::KeepScanning
        );
    }

    #[test]
    fn volume_scan_keeps_scanning_after_other_firmware_errors() {
        let firmware_error = 1usize << (usize::BITS - 1) | 1;
        assert_eq!(
            volume_scan_step(firmware_error, true),
            VolumeScanStep::KeepScanning
        );
    }

    #[test]
    fn parse_handle_count_accepts_exact_multiples() {
        assert_eq!(parse_handle_count(8, 8), Ok(1));
        assert_eq!(parse_handle_count(64, 8), Ok(8));
        assert_eq!(parse_handle_count(8, 4), Ok(2));
    }

    #[test]
    fn parse_handle_count_rejects_zero_and_truncated_counts() {
        assert_eq!(parse_handle_count(0, 8), Err("LOCATE_SIZE_INVALID"));
        assert_eq!(parse_handle_count(10, 8), Err("LOCATE_SIZE_INVALID"));
        assert_eq!(parse_handle_count(64, 0), Err("LOCATE_SIZE_INVALID"));
    }
}
