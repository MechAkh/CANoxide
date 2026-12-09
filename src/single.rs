//! One GUI window per data folder. A second start of the GUI with the same
//! data folder brings the first window to the front (Windows) or says that
//! CANoxide is already running (Linux), and exits. The setting "Allow more
//! than one window" and the switch `--new-instance` skip the check. The CLI
//! does not use this module.
//!
//! The decision logic (the names, the switch, the window match) is here
//! with its tests; the OS calls are thin and run only from `ui::run`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The command-line switch of the GUI that skips the check.
pub const NEW_INSTANCE_SWITCH: &str = "--new-instance";

/// The text of the message when the first window cannot be shown.
pub const ALREADY_RUNNING: &str = "CANoxide is already running";

/// The lock file in the data folder (Linux).
pub const LOCK_FILE: &str = ".instance.lock";

/// The arguments (without the program name) hold `--new-instance`.
pub fn has_new_instance_switch<I: IntoIterator<Item = OsString>>(args: I) -> bool {
    args.into_iter().any(|a| a == NEW_INSTANCE_SWITCH)
}

/// The check runs unless the setting or the switch allows more windows.
pub fn check_needed(allow_multi_instance: bool, switch: bool) -> bool {
    !allow_multi_instance && !switch
}

/// 64-bit FNV-1a: a hash that is the same in every build (the hasher of the
/// standard library may change between versions).
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The text of the data folder that the name is made from: the absolute
/// path when it can be found, lower case on Windows (the file system there
/// ignores the case), without a trailing separator.
pub fn path_key(dir: &Path) -> String {
    let p: PathBuf = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut s = p.to_string_lossy().to_string();
    while s.len() > 1 && (s.ends_with('/') || s.ends_with('\\')) {
        s.pop();
    }
    if cfg!(windows) {
        s = s.to_lowercase();
    }
    s
}

/// The name of the named mutex (Windows) of a data folder key: a hash of
/// the path, so that no folder or user name is in it as clear text.
pub fn mutex_name(key: &str) -> String {
    format!("Local\\CANoxide-{:016x}", fnv1a64(key.as_bytes()))
}

/// The lock file of a data folder (Linux).
pub fn lock_path(dir: &Path) -> PathBuf {
    dir.join(LOCK_FILE)
}

/// A window title of the GUI ("CANoxide 0.7.0").
pub fn title_matches(title: &str) -> bool {
    title == crate::PRODUCT_NAME || title.strip_prefix(crate::PRODUCT_NAME).is_some_and(|r| r.starts_with(' '))
}

/// The exe of another process is the same program as this one: the same
/// file name (case ignored on Windows).
pub fn same_exe(own: &Path, other: &Path) -> bool {
    match (own.file_name(), other.file_name()) {
        (Some(a), Some(b)) => {
            let (a, b) = (a.to_string_lossy(), b.to_string_lossy());
            if cfg!(windows) {
                a.eq_ignore_ascii_case(&b)
            } else {
                a == b
            }
        }
        _ => false,
    }
}

/// Who runs the GUI of this data folder.
pub enum Instance {
    /// This process is the first one: keep the guard while the window is open.
    First(Guard),
    /// Another process has the data folder.
    Second,
}

/// Held by the first process; the OS frees it when the process ends.
pub struct Guard {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(target_os = "linux")]
    _file: std::fs::File,
}

#[cfg(windows)]
#[allow(unsafe_code)]
impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateMutexW and is closed once.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.handle) };
    }
}

/// Find out whether another process has the data folder `dir`. When the
/// check itself fails, this process counts as the first one (a window too
/// many is better than none).
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn acquire(dir: &Path) -> Option<Instance> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = mutex_name(&path_key(dir)).encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: a null security descriptor and a NUL-terminated name.
    let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if h.is_null() {
        return None;
    }
    // SAFETY: plain query of the error of the call above.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: the handle is valid and not used again.
        unsafe { CloseHandle(h) };
        return Some(Instance::Second);
    }
    Some(Instance::First(Guard { handle: h }))
}

/// Linux: an advisory lock (`flock`) on a file in the data folder.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub fn acquire(dir: &Path) -> Option<Instance> {
    use std::os::unix::io::AsRawFd;
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lock_path(dir)).ok()?;
    // SAFETY: flock on the open descriptor of `file`, which lives in the guard.
    let r = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if r == 0 {
        return Some(Instance::First(Guard { _file: file }));
    }
    let err = std::io::Error::last_os_error().raw_os_error();
    if err == Some(libc::EWOULDBLOCK) {
        Some(Instance::Second)
    } else {
        None
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn acquire(_dir: &Path) -> Option<Instance> {
    None
}

/// Windows: bring the window of the first process to the front (restored
/// when it is minimised); when no window is found, a message box.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn show_first() {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONINFORMATION, MB_OK, SW_RESTORE};

    struct Search {
        own_pid: u32,
        own_exe: PathBuf,
        found: HWND,
    }

    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam is the address of the Search of `show_first`, alive during EnumWindows.
        let s = unsafe { &mut *(lparam as *mut Search) };
        // SAFETY: hwnd is a window handle given by EnumWindows.
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let mut buf = [0u16; 256];
        // SAFETY: the buffer length is passed.
        let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 0 || !title_matches(&String::from_utf16_lossy(&buf[..n as usize])) {
            return 1;
        }
        let mut pid = 0u32;
        // SAFETY: valid out pointer.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == 0 || pid == s.own_pid {
            return 1;
        }
        match process_exe(pid) {
            Some(exe) if same_exe(&s.own_exe, &exe) => {
                s.found = hwnd;
                0
            }
            _ => 1,
        }
    }

    let mut s = Search { own_pid: std::process::id(), own_exe: std::env::current_exe().unwrap_or_default(), found: std::ptr::null_mut() };
    // SAFETY: the callback only reads the windows and writes `s`, which outlives the call.
    unsafe { EnumWindows(Some(each), &mut s as *mut Search as LPARAM) };
    if !s.found.is_null() {
        // SAFETY: a window handle found above.
        unsafe {
            if IsIconic(s.found) != 0 {
                ShowWindow(s.found, SW_RESTORE);
            }
            SetForegroundWindow(s.found);
        }
        return;
    }
    let text: Vec<u16> = ALREADY_RUNNING.encode_utf16().chain(std::iter::once(0)).collect();
    let caption: Vec<u16> = crate::PRODUCT_NAME.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated texts, no owner window.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONINFORMATION) };
}

/// The exe path of a process (Windows).
#[cfg(windows)]
#[allow(unsafe_code)]
fn process_exe(pid: u32) -> Option<PathBuf> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a query-only handle, closed below.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: the buffer length is passed in `len`.
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
    // SAFETY: the handle is valid and closed once.
    unsafe { CloseHandle(h) };
    if ok == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}

/// Linux: a message dialog (Wayland does not let a program raise the
/// window of another one).
#[cfg(target_os = "linux")]
pub fn show_first() {
    eprintln!("{ALREADY_RUNNING}");
    let _ = rfd::MessageDialog::new().set_title(crate::PRODUCT_NAME).set_description(ALREADY_RUNNING).set_level(rfd::MessageLevel::Info).set_buttons(rfd::MessageButtons::Ok).show();
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn show_first() {
    eprintln!("{ALREADY_RUNNING}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_is_found() {
        let a = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(has_new_instance_switch(a(&["--new-instance"])));
        assert!(has_new_instance_switch(a(&["x", "--new-instance"])));
        assert!(!has_new_instance_switch(a(&[])));
        assert!(!has_new_instance_switch(a(&["--new-instances", "new-instance", "--NEW-INSTANCE"])));
    }

    #[test]
    fn check_rule() {
        assert!(check_needed(false, false));
        assert!(!check_needed(true, false));
        assert!(!check_needed(false, true));
        assert!(!check_needed(true, true));
    }

    #[test]
    fn mutex_name_is_a_hash() {
        let a = mutex_name("d:\\tools\\canoxide\\canoxide_data");
        assert_eq!(a, mutex_name("d:\\tools\\canoxide\\canoxide_data"), "the same name each time");
        assert_ne!(a, mutex_name("d:\\tools\\canoxide2\\canoxide_data"));
        let hex = a.strip_prefix("Local\\CANoxide-").expect("prefix");
        assert_eq!(hex.len(), 16);
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(!a.to_lowercase().contains("tools"), "no clear text of the path");
        // FNV-1a of the empty text is the offset basis.
        assert_eq!(mutex_name(""), "Local\\CANoxide-cbf29ce484222325");
    }

    #[test]
    fn path_key_forms() {
        let dir = std::env::temp_dir().join(format!("canoxide_single_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let with_sep = PathBuf::from(format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR));
        assert_eq!(path_key(&dir), path_key(&with_sep), "a trailing separator does not count");
        if cfg!(windows) {
            let upper = PathBuf::from(dir.display().to_string().to_uppercase());
            assert_eq!(path_key(&dir), path_key(&upper), "the case does not count on Windows");
            assert_eq!(path_key(&dir), path_key(&dir).to_lowercase());
        }
        // A folder that does not exist keeps its text.
        let missing = dir.join("missing");
        assert!(path_key(&missing).ends_with("missing"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(lock_path(Path::new("data")), Path::new("data").join(".instance.lock"));
    }

    #[test]
    fn window_match() {
        assert!(title_matches("CANoxide"));
        assert!(title_matches("CANoxide 0.7.0"));
        assert!(!title_matches("CANoxide-cli"));
        assert!(!title_matches("canoxide 0.7.0"));
        assert!(!title_matches("Notes - CANoxide"));
        assert!(same_exe(Path::new("C:/a/CANoxide.exe"), Path::new("D:/b/CANoxide.exe")));
        if cfg!(windows) {
            assert!(same_exe(Path::new("C:/a/CANoxide.exe"), Path::new("D:/b/canoxide.EXE")));
        }
        assert!(!same_exe(Path::new("C:/a/CANoxide.exe"), Path::new("C:/a/canoxide-cli.exe")));
        assert!(!same_exe(Path::new(""), Path::new("C:/a/CANoxide.exe")));
    }
}
