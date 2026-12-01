use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use directories::ProjectDirs;

static EXE_DIR: OnceLock<PathBuf> = OnceLock::new();

fn get_base_dir() -> Result<PathBuf, String> {
    match ProjectDirs::from("cc", "steami", "daplink-easyflash") {
        Some(b) => Ok(b.data_dir().to_path_buf()),
        None => {
            Err("No valid home directory path could be retrieved from the operating system".into())
        }
    }
}

pub fn set_exe_dir(pathbuf: PathBuf) {
    let _ = EXE_DIR.set(pathbuf);
}

pub fn get_exe_dir() -> Result<PathBuf, String> {
    EXE_DIR
        .get()
        .cloned()
        .ok_or_else(|| "No base path available. This error should not be happen !".into())
}

pub fn get_configs_dir() -> Result<PathBuf, String> {
    let base = get_exe_dir()?;

    let script = base.join("configs");

    if !script.exists() {
        return Err(format!(
            "The configs folder does not exist (exe_dir: {})",
            base.to_str().unwrap_or("not defined")
        ));
    }

    Ok(script)
}

pub fn get_wireless_stack_dir() -> Result<PathBuf, String> {
    let base = get_exe_dir()?;

    let script = base.join("wireless_stack");

    if !script.exists() {
        return Err(format!(
            "The wireless_stack folder does not exist (exe_dir: {})",
            base.to_str().unwrap_or("not defined")
        ));
    }

    Ok(script)
}

pub fn get_tmp_dir() -> Result<PathBuf, String> {
    let base = get_base_dir()?;

    let tmp = base.join("tmp");

    if !tmp.exists() && fs::create_dir_all(&tmp).is_err() {
        match fs::create_dir_all(&tmp) {
            Ok(_) => (),
            Err(e) => {
                return Err(format!("Failed to create tmp directory {e}"));
            }
        }
    }

    Ok(tmp)
}

pub fn get_settings_dir() -> Result<PathBuf, String> {
    let base = get_base_dir()?;

    let tmp = base.join("settings");

    if !tmp.exists() && fs::create_dir_all(&tmp).is_err() {
        match fs::create_dir_all(&tmp) {
            Ok(_) => (),
            Err(e) => {
                return Err(format!("Failed to create settings directory {e}"));
            }
        }
    }

    Ok(tmp)
}

/// The OpenOCD program to run: the one shipped next to the executable in the
/// release archives (`openocd.exe` on Windows, `bin/openocd` on Linux, where
/// it finds its libraries in `../libexec`), otherwise `openocd` from the PATH.
///
/// `Command::new("openocd")` alone would never pick the shipped one on Linux:
/// unlike Windows, Linux does not look in the application directory.
pub fn openocd_program() -> PathBuf {
    openocd_program_in(get_exe_dir().ok().as_deref())
}

fn openocd_program_in(exe_dir: Option<&Path>) -> PathBuf {
    let name = format!("openocd{}", std::env::consts::EXE_SUFFIX);

    if let Some(base) = exe_dir {
        for candidate in [base.join(&name), base.join("bin").join(&name)] {
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    PathBuf::from("openocd")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let unique = format!("easyflash-test-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn openocd_name() -> String {
        format!("openocd{}", std::env::consts::EXE_SUFFIX)
    }

    #[test]
    fn openocd_falls_back_to_path() {
        let dir = temp_dir("fallback");
        assert_eq!(openocd_program_in(Some(&dir)), PathBuf::from("openocd"));
        assert_eq!(openocd_program_in(None), PathBuf::from("openocd"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn openocd_next_to_the_executable() {
        let dir = temp_dir("flat");
        let program = dir.join(openocd_name());
        fs::write(&program, b"").unwrap();
        assert_eq!(openocd_program_in(Some(&dir)), program);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn openocd_in_bin_subdirectory() {
        let dir = temp_dir("bin");
        fs::create_dir_all(dir.join("bin")).unwrap();
        let program = dir.join("bin").join(openocd_name());
        fs::write(&program, b"").unwrap();
        assert_eq!(openocd_program_in(Some(&dir)), program);
        fs::remove_dir_all(&dir).unwrap();
    }
}
