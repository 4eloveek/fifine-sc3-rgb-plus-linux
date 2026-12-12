//! Windows integration. HID protocol references are credited in usb_windows.rs.

use crate::{error, Result};
use std::{
    env,
    ffi::OsStr,
    fs::File,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::ExitStatusExt,
    },
    path::Path,
    process::ExitStatus,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE},
    Storage::FileSystem::{
        LockFileEx, MoveFileExW, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    },
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
        Registry::{
            RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY_CURRENT_USER,
            KEY_SET_VALUE, REG_SZ,
        },
        Threading::{GetExitCodeProcess, WaitForSingleObject},
        IO::OVERLAPPED,
    },
    UI::{
        Shell::{
            ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
            SHELLEXECUTEINFOW,
        },
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

pub fn wide(value: impl AsRef<OsStr>) -> Result<Vec<u16>> {
    let mut units: Vec<_> = value.as_ref().encode_wide().collect();
    if units.contains(&0) {
        return Err(error("A Windows path contains a null character"));
    }
    units.push(0);
    Ok(units)
}

pub fn config_home() -> std::path::PathBuf {
    env::var_os("APPDATA").map(Into::into).unwrap_or_else(|| {
        std::path::PathBuf::from(env::var_os("USERPROFILE").unwrap_or_default())
            .join("AppData/Roaming")
    })
}

pub fn replace_file(from: &Path, to: &Path) -> Result<()> {
    let (from, to) = (wide(from)?, wide(to)?);
    // Both buffers are terminated and alive for the synchronous rename.
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

pub fn lock(file: &File) -> Result<()> {
    let mut overlapped = OVERLAPPED::default();
    // A synchronous file handle; the byte-range lock lives until the file closes.
    if unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    } == 0
    {
        return Err(error(format!(
            "Another FIFINE SC3 RGB+ instance is running or the settings lock is unavailable: {}",
            io::Error::last_os_error()
        )));
    }
    Ok(())
}

pub struct Process(Option<OwnedHandle>);

impl Process {
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let Some(handle) = &self.0 else {
            return Ok(Some(ExitStatus::from_raw(0)));
        };
        let wait = unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) };
        if wait == windows_sys::Win32::Foundation::WAIT_TIMEOUT {
            return Ok(None);
        }
        if wait != windows_sys::Win32::Foundation::WAIT_OBJECT_0 {
            return Err(io::Error::last_os_error());
        }
        let mut code = 0;
        if unsafe { GetExitCodeProcess(handle.as_raw_handle(), &mut code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Some(ExitStatus::from_raw(code)))
    }
}

pub fn launch(path: &Path) -> Result<Process> {
    crate::trace::record(
        "ShellExecuteExW.begin",
        || serde_json::json!({"path": path}),
    );
    // Shell extensions used by .lnk activation expect an initialized COM apartment.
    let initialized = unsafe {
        CoInitializeEx(
            ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    if initialized < 0 {
        return Err(error(format!(
            "Windows shell initialization failed ({initialized:#x})"
        )));
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }
    let _apartment = Apartment;
    let file = wide(path)?;
    let verb = wide("open")?;
    let directory = wide(
        path.parent()
            .ok_or_else(|| error("Missing application directory"))?,
    )?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpDirectory: directory.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // ShellExecute preserves .lnk arguments and working directories. No command shell.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let err = io::Error::last_os_error();
        crate::trace::record(
            "ShellExecuteExW.failed",
            || serde_json::json!({"path": path, "error": err.to_string(), "code": err.raw_os_error()}),
        );
        return Err(err.into());
    }
    crate::trace::record(
        "ShellExecuteExW.ok",
        || serde_json::json!({"path": path, "process_handle": !info.hProcess.is_null()}),
    );
    Ok(Process((!info.hProcess.is_null()).then(|| unsafe {
        OwnedHandle::from_raw_handle(info.hProcess)
    })))
}

fn quote_arg(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for ch in value.chars() {
        if ch == '\\' {
            slashes += 1;
            continue;
        }
        result.extend(std::iter::repeat_n(
            '\\',
            if ch == '"' { slashes * 2 + 1 } else { slashes },
        ));
        slashes = 0;
        result.push(ch);
    }
    result.extend(std::iter::repeat_n('\\', slashes * 2));
    result.push('"');
    result
}

pub fn autostart(
    enabled: bool,
    python: Option<&Path>,
    project: Option<&Path>,
    launcher: Option<&Path>,
) -> Result<()> {
    let command = if enabled {
        let program = launcher
            .or(python)
            .ok_or_else(|| error("Missing autostart command"))?;
        if !program.is_absolute() || !program.is_file() {
            return Err(error(
                "Autostart requires an existing application by its full path",
            ));
        }
        let mut text = quote_arg(&program.to_string_lossy());
        if launcher.is_none() {
            if let Some(project) = project {
                let code = format!("import sys; sys.path.insert(0, {}); from sc3rgb.app import main; raise SystemExit(main())", serde_json::to_string(&project.to_string_lossy())?);
                text.push_str(&format!(" -c {}", quote_arg(&code)));
            } else {
                text.push_str(" -m sc3rgb");
            }
        }
        text.push_str(" --start-hidden");
        Some(wide(text)?)
    } else {
        None
    };
    let key_path = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run")?;
    let name = wide("FIFINE SC3 RGB+ Rust")?;
    let mut key = ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_path.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_SET_VALUE,
            ptr::null(),
            &mut key,
            ptr::null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32).into());
    }
    let status = unsafe {
        let status = if let Some(command) = command {
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(key, name.as_ptr())
        };
        RegCloseKey(key);
        status
    };
    if status != ERROR_SUCCESS && !(status == ERROR_FILE_NOT_FOUND && !enabled) {
        return Err(io::Error::from_raw_os_error(status as i32).into());
    }
    Ok(())
}

pub fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_command_arguments_keep_spaces_quotes_and_trailing_slashes() {
        assert_eq!(
            quote_arg(r"C:\Program Files\SC3\app.exe"),
            r#""C:\Program Files\SC3\app.exe""#
        );
        assert_eq!(quote_arg("a\\\"b\\"), "\"a\\\\\\\"b\\\\\"");
        assert!(wide("invalid\0path").is_err());
    }

    #[test]
    fn file_replacement_and_exclusive_lock_work_on_windows() {
        let path = env::temp_dir().join(format!("sc3-windows-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let old = path.join("settings.json");
        let new = path.join("settings.tmp");
        std::fs::write(&old, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();
        replace_file(&new, &old).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"new");
        let first = File::options().write(true).open(&old).unwrap();
        let second = File::options().write(true).open(&old).unwrap();
        lock(&first).unwrap();
        assert!(lock(&second).is_err());
        drop(first);
        lock(&second).unwrap();
        drop(second);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn shell_launch_reports_missing_targets() {
        assert!(launch(&env::temp_dir().join("nonexistent-sc3-application.exe")).is_err());
    }

    #[test]
    fn shell_launch_repeats_exe_and_lnk_with_unicode_paths_and_shortcut_arguments() {
        use std::{
            fs,
            process::Command,
            thread,
            time::{Duration, Instant},
        };
        let path = env::temp_dir().join(format!("sc3 launch Ярлык {}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        let system = std::path::PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32");
        // whoami exits successfully without opening a UI or starting a user app.
        let exe = path.join("Sample App.exe");
        fs::copy(system.join("whoami.exe"), &exe).unwrap();
        let workdir = env::temp_dir();
        let marker_name = format!("sc3-launches-{}.txt", std::process::id());
        let launch_log = workdir.join(&marker_name);
        let shortcut = path.join("Sample Shortcut.lnk");
        // WSH's Save fails for a non-ASCII shortcut filename on hosted Windows.
        // Create it in the temp root, then move it to the Unicode path tested below.
        let shortcut_staging =
            env::temp_dir().join(format!("sc3 launch shortcut {}.lnk", std::process::id()));
        let script = path.join("shortcut.vbs");
        let source = format!(
            "Set shell = CreateObject(\"WScript.Shell\")\r\nSet link = shell.CreateShortcut(\"{}\")\r\nlink.TargetPath = \"{}\"\r\nlink.Arguments = \"/d /c echo SC3>>{}\"\r\nlink.WorkingDirectory = \"{}\"\r\nlink.WindowStyle = 7\r\nlink.Save\r\n",
            shortcut_staging.display(), system.join("cmd.exe").display(), marker_name, workdir.display()
        );
        let bytes: Vec<_> = std::iter::once(0xfeffu16)
            .chain(source.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        fs::write(&script, bytes).unwrap();
        let created = Command::new(system.join("cscript.exe"))
            .arg("//NoLogo")
            .arg(&script)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&created.stdout);
        let stderr = String::from_utf8_lossy(&created.stderr);
        assert!(
            created.status.success(),
            "cscript failed to create the test shortcut; stdout: {stdout}; stderr: {stderr}"
        );
        assert!(
            shortcut_staging.is_file(),
            "cscript exited successfully without creating the test shortcut; stdout: {stdout}; stderr: {stderr}"
        );
        fs::rename(&shortcut_staging, &shortcut).unwrap();
        for target in [&exe, &shortcut] {
            for attempt in 1..=3 {
                let mut process = launch(target).unwrap();
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let finished = process
                        .try_wait()
                        .unwrap()
                        .map(|status| {
                            assert!(status.success());
                            true
                        })
                        .unwrap_or(false);
                    // Shell activation may return no process handle for a .lnk.
                    // Observe its actual effect, including arguments and cwd.
                    let recorded = target != &shortcut
                        || fs::read_to_string(&launch_log).is_ok_and(|text| {
                            text.lines().filter(|line| *line == "SC3").count() == attempt
                        });
                    if finished && recorded {
                        break;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "Launched helper did not finish: target={}, attempt={attempt}, process_finished={finished}, shortcut_recorded={recorded}, output={:?}",
                        target.display(),
                        fs::read_to_string(&launch_log).ok()
                    );
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
        fs::remove_file(exe).unwrap();
        let _ = fs::remove_file(launch_log);
        assert!(launch(&path.join("Sample App.exe")).is_err());
        fs::remove_dir_all(path).unwrap();
    }
}
