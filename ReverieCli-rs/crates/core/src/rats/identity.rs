use super::*;

pub(super) fn validate_executable(provider: &ProviderSpec, path: &Path) -> RatsResult<()> {
    if !path.is_absolute() || !path.is_file() {
        return Err(failure("executable_validation_failed"));
    }
    if provider.executable_identity == "product_name" {
        #[cfg(windows)]
        {
            if !product_names(path)
                .iter()
                .any(|name| provider.executable_product_names.contains(name))
            {
                return Err(failure("executable_validation_failed"));
            }
        }
        #[cfg(not(windows))]
        {
            // A missing PE resource is not a reason to discard a registration.
            // Native process activation applies the stricter platform policy below.
        }
    }
    Ok(())
}
pub(super) fn process_matches(pid: u32, path: &Path) -> RatsResult<()> {
    #[cfg(unix)]
    validate_native_image(path)?;
    let observed = process_image(pid)?;
    if key(&observed) != key(&absolute(path)?) {
        return Err(failure("process_executable_mismatch"));
    }
    Ok(())
}

pub(super) fn provider_process_matches(
    provider: &ProviderSpec,
    pid: u32,
    path: &Path,
) -> RatsResult<()> {
    #[cfg(not(windows))]
    if provider.executable_identity == "product_name" && provider.provider_id != "reverie.engine" {
        return Err(failure("identity_unavailable"));
    }
    #[cfg(windows)]
    let _ = provider;
    process_matches(pid, path)
}

#[cfg(unix)]
fn validate_native_image(path: &Path) -> RatsResult<()> {
    use std::{io::Read, os::unix::fs::PermissionsExt};
    let mut file = fs::File::open(path).map_err(|_| failure("identity_unavailable"))?;
    let metadata = file
        .metadata()
        .map_err(|_| failure("identity_unavailable"))?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
        return Err(failure("identity_unavailable"));
    }
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic)
        .map_err(|_| failure("identity_unavailable"))?;
    #[cfg(target_os = "linux")]
    let native = magic == *b"\x7fELF";
    #[cfg(target_os = "macos")]
    let native = [
        [0xfe, 0xed, 0xfa, 0xce],
        [0xce, 0xfa, 0xed, 0xfe],
        [0xfe, 0xed, 0xfa, 0xcf],
        [0xcf, 0xfa, 0xed, 0xfe],
        [0xca, 0xfe, 0xba, 0xbe],
        [0xbe, 0xba, 0xfe, 0xca],
        [0xca, 0xfe, 0xba, 0xbf],
        [0xbf, 0xba, 0xfe, 0xca],
    ]
    .contains(&magic);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let native = false;
    if !native {
        return Err(failure("identity_unavailable"));
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn process_image(pid: u32) -> RatsResult<PathBuf> {
    use std::{ffi::c_void, os::windows::ffi::OsStringExt};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn WaitForSingleObject(handle: *mut c_void, millis: u32) -> u32;
        fn QueryFullProcessImageNameW(
            handle: *mut c_void,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
    }
    if pid == 0 {
        return Err(failure("invalid_process_id"));
    }
    // SAFETY: OS handles/buffers are validated and the acquired handle is closed on every path.
    unsafe {
        let handle = OpenProcess(0x1000 | 0x100000, 0, pid);
        if handle.is_null() {
            return Err(failure("identity_unavailable"));
        }
        let result = (|| {
            if WaitForSingleObject(handle, 0) != 0x102 {
                return Err(failure("process_executable_mismatch"));
            }
            let mut bytes = vec![0u16; 32768];
            let mut size = bytes.len() as u32;
            if QueryFullProcessImageNameW(handle, 0, bytes.as_mut_ptr(), &mut size) == 0
                || size as usize >= bytes.len()
                || WaitForSingleObject(handle, 0) != 0x102
            {
                return Err(failure("identity_unavailable"));
            }
            let path = PathBuf::from(std::ffi::OsString::from_wide(&bytes[..size as usize]));
            absolute(&path)
        })();
        CloseHandle(handle);
        result
    }
}

#[cfg(windows)]
pub(super) fn product_names(path: &Path) -> Vec<String> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt};
    #[link(name = "version")]
    unsafe extern "system" {
        fn GetFileVersionInfoSizeW(path: *const u16, ignored: *mut u32) -> u32;
        fn GetFileVersionInfoW(path: *const u16, handle: u32, len: u32, data: *mut c_void) -> i32;
        fn VerQueryValueW(
            data: *const c_void,
            query: *const u16,
            value: *mut *mut c_void,
            len: *mut u32,
        ) -> i32;
    }
    let wide = path
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    // SAFETY: VersionInfo returns spans inside the allocated version resource; all sizes are checked.
    unsafe {
        let mut ignored = 0;
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), &mut ignored);
        if size == 0 || size > 4 * 1024 * 1024 {
            return vec![];
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return vec![];
        }
        let query = "\\VarFileInfo\\Translation"
            .encode_utf16()
            .chain(Some(0))
            .collect::<Vec<_>>();
        let (mut pointer, mut len) = (std::ptr::null_mut(), 0);
        if VerQueryValueW(data.as_ptr().cast(), query.as_ptr(), &mut pointer, &mut len) == 0
            || pointer.is_null()
            || len < 4
        {
            return vec![];
        }
        let translations =
            std::slice::from_raw_parts(pointer.cast::<u16>(), len as usize / 2).to_vec();
        let mut names = vec![];
        for pair in translations.chunks_exact(2).take(256) {
            let query = format!(
                "\\StringFileInfo\\{:04x}{:04x}\\ProductName",
                pair[0], pair[1]
            )
            .encode_utf16()
            .chain(Some(0))
            .collect::<Vec<_>>();
            let (mut pointer, mut len) = (std::ptr::null_mut(), 0);
            if VerQueryValueW(data.as_ptr().cast(), query.as_ptr(), &mut pointer, &mut len) != 0
                && !pointer.is_null()
                && len > 0
                && len <= 32768
            {
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(
                    pointer.cast::<u16>(),
                    len as usize,
                ))
                .trim_end_matches('\0')
                .to_string();
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }
}
#[cfg(not(windows))]
pub(super) fn product_names(_path: &Path) -> Vec<String> {
    vec![]
}

#[cfg(target_os = "linux")]
pub(super) fn process_image(pid: u32) -> RatsResult<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    let process = PathBuf::from(format!("/proc/{pid}"));
    let metadata = fs::metadata(&process).map_err(|_| failure("identity_unavailable"))?;
    // SAFETY: geteuid has no arguments or memory side effects.
    if metadata.uid() != unsafe { geteuid() } {
        return Err(failure("identity_unavailable"));
    }
    let before =
        fs::read_to_string(process.join("stat")).map_err(|_| failure("identity_unavailable"))?;
    if before
        .rsplit_once(')')
        .is_none_or(|(_, tail)| tail.split_whitespace().next() == Some("Z"))
    {
        return Err(failure("identity_unavailable"));
    }
    let image = fs::read_link(process.join("exe")).map_err(|_| failure("identity_unavailable"))?;
    let after =
        fs::read_to_string(process.join("stat")).map_err(|_| failure("identity_unavailable"))?;
    let start = |stat: &str| {
        stat.rsplit_once(')')
            .and_then(|(_, tail)| tail.split_whitespace().nth(19))
            .map(String::from)
    };
    if start(&before).is_none()
        || start(&before) != start(&after)
        || after
            .rsplit_once(')')
            .is_none_or(|(_, tail)| tail.split_whitespace().next() == Some("Z"))
        || fs::metadata(&process)
            .map_err(|_| failure("identity_unavailable"))?
            .uid()
            != metadata.uid()
        || fs::read_link(process.join("exe")).map_err(|_| failure("identity_unavailable"))? != image
    {
        return Err(failure("identity_unavailable"));
    }
    absolute(&image)
}
#[cfg(target_os = "macos")]
pub(super) fn process_image(pid: u32) -> RatsResult<PathBuf> {
    use std::ffi::{CStr, c_void};
    #[repr(C)]
    struct BsdInfo {
        flags: u32,
        status: u32,
        exit_status: u32,
        pid: u32,
        ppid: u32,
        uid: u32,
        gid: u32,
        ruid: u32,
        rgid: u32,
        svuid: u32,
        svgid: u32,
        reserved: u32,
        comm: [i8; 16],
        name: [i8; 32],
        files: u32,
        pgid: u32,
        job_count: u32,
        terminal: u32,
        terminal_pgid: u32,
        nice: i32,
        start_seconds: u64,
        start_microseconds: u64,
    }
    #[link(name = "proc")]
    unsafe extern "C" {
        fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32;
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
    }
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    if pid == 0 || pid > i32::MAX as u32 {
        return Err(failure("invalid_process_id"));
    }
    // SAFETY: libproc receives correctly sized fixed-layout buffers; truncated/foreign/zombie records fail closed.
    unsafe {
        let mut info: BsdInfo = std::mem::zeroed();
        if proc_pidinfo(
            pid as i32,
            3,
            0,
            (&mut info as *mut BsdInfo).cast(),
            std::mem::size_of::<BsdInfo>() as i32,
        ) != std::mem::size_of::<BsdInfo>() as i32
            || info.pid != pid
            || info.uid != geteuid()
            || info.status == 5
        {
            return Err(failure("identity_unavailable"));
        }
        let mut path = [0i8; 4096];
        let path_length = proc_pidpath(pid as i32, path.as_mut_ptr().cast(), path.len() as u32);
        if path_length <= 0 || path_length as usize >= path.len() {
            return Err(failure("identity_unavailable"));
        }
        let path = PathBuf::from(
            CStr::from_ptr(path.as_ptr())
                .to_str()
                .map_err(|_| failure("identity_unavailable"))?,
        );
        let mut after: BsdInfo = std::mem::zeroed();
        if proc_pidinfo(
            pid as i32,
            3,
            0,
            (&mut after as *mut BsdInfo).cast(),
            std::mem::size_of::<BsdInfo>() as i32,
        ) != std::mem::size_of::<BsdInfo>() as i32
            || after.pid != pid
            || after.uid != info.uid
            || after.status == 5
            || (after.start_seconds, after.start_microseconds)
                != (info.start_seconds, info.start_microseconds)
        {
            return Err(failure("identity_unavailable"));
        }
        absolute(&path)
    }
}
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub(super) fn process_image(_pid: u32) -> RatsResult<PathBuf> {
    Err(failure("identity_unavailable"))
}
