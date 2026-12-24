//! Starting with the computer. Windows: the signed-in user's Run key. Elsewhere Flint writes
//! nothing: it prints the file for the person to put in place.

/// The Run key's value.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn run_command(exe: &str) -> String {
    format!("\"{exe}\" watch")
}

#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
pub fn systemd_unit(exe: &str) -> String {
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    format!(
        "[Unit]\nDescription=Flint background sync\n\n[Service]\nExecStart=\"{exe}\" watch\n\
         Restart=on-failure\nRestartSec=60\n\n[Install]\nWantedBy=default.target\n"
    )
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn launch_agent(exe: &str) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n\
         \t<key>Label</key><string>flint.watch</string>\n\
         \t<key>ProgramArguments</key><array><string>{exe}</string><string>watch</string></array>\n\
         \t<key>RunAtLoad</key><true/>\n\
         </dict></plist>\n"
    )
}

#[cfg(windows)]
mod registry {
    use std::ffi::c_void;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegSetKeyValueW(
            key: isize,
            subkey: *const u16,
            name: *const u16,
            kind: u32,
            data: *const c_void,
            bytes: u32,
        ) -> i32;
        fn RegDeleteKeyValueW(key: isize, subkey: *const u16, name: *const u16) -> i32;
        fn RegGetValueW(
            key: isize,
            subkey: *const u16,
            name: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            bytes: *mut u32,
        ) -> i32;
    }

    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Flint";
    const REG_SZ: u32 = 1;
    const RRF_RT_REG_SZ: u32 = 2;
    const NOT_FOUND: i32 = 2;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub fn write(command: Option<&str>) -> Result<(), i32> {
        let (run, name) = (wide(RUN), wide(NAME));
        // Safety: every string is NUL-terminated and outlives the call; the size is in bytes.
        let error = unsafe {
            match command {
                Some(c) => {
                    let data = wide(c);
                    let bytes = (data.len() * 2) as u32;
                    let at = data.as_ptr().cast();
                    RegSetKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), name.as_ptr(), REG_SZ, at, bytes)
                }
                None => match RegDeleteKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), name.as_ptr()) {
                    NOT_FOUND => 0,
                    e => e,
                },
            }
        };
        if error == 0 {
            Ok(())
        } else {
            Err(error)
        }
    }

    pub fn there() -> bool {
        let (run, name) = (wide(RUN), wide(NAME));
        let mut bytes = 0;
        // Safety: asks for the size only; the strings outlive the call.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                run.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut bytes,
            ) == 0
        }
    }
}

fn exe() -> Result<String, String> {
    std::env::current_exe().map(|p| p.display().to_string()).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn is_on() -> bool {
    registry::there()
}

#[cfg(windows)]
pub fn set(on: bool) -> Result<(), String> {
    let command = run_command(&exe()?);
    registry::write(on.then_some(command.as_str())).map_err(|e| format!("Windows refused the change ({e})"))
}

#[cfg(windows)]
pub fn show(on: Option<bool>) -> Result<(), String> {
    if let Some(on) = on {
        set(on)?;
    }
    println!("the background sync {} when you sign in to Windows", if is_on() { "starts" } else { "does not start" });
    Ok(())
}

#[cfg(not(windows))]
pub fn is_on() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set(_: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn show(_: Option<bool>) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        println!(
            "Flint does not change what starts by itself. Save this as\n\
             ~/Library/LaunchAgents/flint.watch.plist, then: launchctl load <that file>\n\
             (to stop: launchctl unload <that file>, and delete it)\n\n{}",
            launch_agent(&exe()?)
        );
    } else {
        println!(
            "Flint does not change what starts by itself. Save this as\n\
             ~/.config/systemd/user/flint-watch.service, then: systemctl --user enable --now flint-watch\n\
             (to stop: systemctl --user disable --now flint-watch)\n\n{}",
            systemd_unit(&exe()?)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_starts_the_watcher_names_the_program_whatever_its_path() {
        assert_eq!(run_command(r"C:\My Tools\flint.exe"), r#""C:\My Tools\flint.exe" watch"#);
        assert!(systemd_unit("/opt/a b/50%/flint").contains("ExecStart=\"/opt/a b/50%%/flint\" watch\n"));
        assert!(launch_agent("/Apps/R&D/flint").contains("<string>/Apps/R&amp;D/flint</string><string>watch</string>"));
    }
}
