//! Moving files to the Recycle Bin (Windows) instead of deleting them for good.

use std::path::PathBuf;

/// Sends `paths` to the Recycle Bin in one shell operation. `hwnd` (0 for none) parents
/// any dialog Windows shows, e.g. when an item is too large for the bin and would be
/// deleted permanently: then Windows asks first.
#[cfg(windows)]
pub fn recycle(paths: &[PathBuf], hwnd: isize) -> Result<(), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct ShFileOpStructW {
        hwnd: isize,
        func: u32,
        from: *const u16,
        to: *const u16,
        flags: u16,
        any_operations_aborted: i32,
        name_mappings: *mut c_void,
        progress_title: *const u16,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHFileOperationW(op: *mut ShFileOpStructW) -> i32;
    }

    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;
    const FOF_WANTNUKEWARNING: u16 = 0x4000;

    if paths.is_empty() {
        return Ok(());
    }
    // pFrom: full paths, each ending in NUL, the whole list ending in an extra NUL.
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.as_os_str().encode_wide());
        from.push(0);
    }
    from.push(0);

    let mut op = ShFileOpStructW {
        hwnd,
        func: FO_DELETE,
        from: from.as_ptr(),
        to: std::ptr::null(),
        flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING,
        any_operations_aborted: 0,
        name_mappings: std::ptr::null_mut(),
        progress_title: std::ptr::null(),
    };
    // SAFETY: `op` is fully initialised and `from` outlives the call.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!(
            "Windows could not move everything to the Recycle Bin (error 0x{code:X}). \
             A file may be open in another program."
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn recycle(_paths: &[PathBuf], _hwnd: isize) -> Result<(), String> {
    Err("Clear folder is only available on Windows.".into())
}
