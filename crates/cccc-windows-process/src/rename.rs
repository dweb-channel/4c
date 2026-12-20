//! Publish an already staged directory without replacing a concurrent checkout.
use std::{io, os::windows::ffi::OsStrExt, path::Path};
use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

pub fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
        if name.contains(&0) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"));
        }
        name.push(0);
        Ok(name)
    }
    let from = wide(from)?;
    let to = wide(to)?;
    // SAFETY: both NUL-terminated strings remain live for the duration of
    // the call. Zero flags prohibit replacement and cross-volume copies.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
