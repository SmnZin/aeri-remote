#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CONFIG_FILE: &str = "aeri-launcher.txt";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn show_error(msg: &str) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut core::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            utype: u32,
        ) -> i32;
    }
    let text: Vec<u16> = std::ffi::OsStr::new(msg)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let title: Vec<u16> = std::ffi::OsStr::new("Aeri Launcher")
        .encode_wide()
        .chain(Some(0))
        .collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
    }
}

#[cfg(not(windows))]
fn show_error(msg: &str) {
    eprintln!("Aeri Launcher: {msg}");
}

fn self_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn read_configured_path(dir: &Path) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(dir.join(CONFIG_FILE)).ok()?;
    for line in raw.lines() {
        let trimmed = line.trim().trim_matches('"');
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            return Some(PathBuf::from(trimmed));
        }
    }
    None
}

fn find_aeri_exe(dir: &Path, cli_first: Option<&str>) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(arg) = cli_first {
        let trimmed = arg.trim().trim_matches('"');
        if !trimmed.is_empty() {
            candidates.push(PathBuf::from(trimmed));
        }
    }
    if let Some(cfg) = read_configured_path(dir) {
        candidates.push(cfg);
    }

    let names: &[&str] = if cfg!(windows) {
        &["ytm-rs.exe", "Aeri.exe", "aeri.exe"]
    } else {
        &["ytm-rs", "aeri"]
    };

    for name in names {
        candidates.push(dir.join(name));
    }
    if let Some(parent) = dir.parent() {
        for name in names {
            candidates.push(parent.join(name));
        }
    }

    candidates.into_iter().find(|p| p.is_file())
}

fn find_remote_exe(dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "aeri-remote.exe"
    } else {
        "aeri-remote"
    };
    let path = dir.join(name);
    path.is_file().then_some(path)
}

fn main() {
    let dir = self_dir();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (cli_aeri, pass_args): (Option<&str>, &[String]) = match args.first() {
        Some(first) if !first.starts_with('-') && Path::new(first).is_file() => {
            (Some(first.as_str()), &args[1..])
        }
        _ => (None, &args[..]),
    };

    let Some(aeri_exe) = find_aeri_exe(&dir, cli_aeri) else {
        show_error(
            "No se encontró ytm-rs.exe / Aeri.exe.\n\n\
             Opciones:\n\
             1) Pon aeri-launcher.exe y aeri-remote.exe en la misma carpeta que tu ytm-rs.exe portable.\n\
             2) O crea un archivo llamado aeri-launcher.txt junto a aeri-launcher.exe con la ruta completa a tu ytm-rs.exe.",
        );
        std::process::exit(1);
    };

    let Some(remote_exe) = find_remote_exe(&dir) else {
        show_error(
            "No se encontró aeri-remote.exe en la misma carpeta que aeri-launcher.exe.",
        );
        std::process::exit(1);
    };

    let aeri_dir = aeri_exe.parent().unwrap_or(&dir);

    // 1. Launch Aeri / ytm-rs portable preserving its working directory (for portable.txt & data/).
    let started = Instant::now();
    let mut aeri_child = match Command::new(&aeri_exe)
        .args(pass_args)
        .current_dir(aeri_dir)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            show_error(&format!("No se pudo abrir {}: {e}", aeri_exe.display()));
            std::process::exit(1);
        }
    };

    // 2. Launch aeri-remote silently (no console window) with --exit-with-aeri.
    let mut remote_cmd = Command::new(&remote_exe);
    remote_cmd
        .arg("--exit-with-aeri")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // Pass portable history.db automatically when present beside Aeri.
    let history_candidate = aeri_dir.join("data").join("history.db");
    if history_candidate.is_file() {
        remote_cmd.arg("--history-db").arg(history_candidate);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        remote_cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut remote_child = remote_cmd.spawn().ok();

    // 3. Sleep at 0% CPU until Aeri exits.
    let _ = aeri_child.wait();

    // If Aeri exited almost immediately (<3s), it probably just focused an already-running
    // instance (deeplink handoff). In that case, leave the remote alone so --exit-with-aeri
    // manages its own lifecycle when the real Aeri window eventually closes.
    if started.elapsed() >= Duration::from_secs(3) {
        if let Some(mut remote) = remote_child.take() {
            let _ = remote.kill();
            let _ = remote.wait();
        }
    }
}
