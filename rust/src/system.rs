//! Settings folder, sound and launch at login.

use std::path::PathBuf;
use std::sync::LazyLock;

/// ITSCUPTIME_DIR overrides the folder, which keeps test runs away from the real settings.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("ITSCUPTIME_DIR") {
        return Some(dir.into());
    }
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
    };
    base.map(|b| b.join("itscuptime"))
}

/// A soft glass chime as a WAV file. Made here, because Apple's Glass sound may not be shipped elsewhere.
static CHIME: LazyLock<Vec<u8>> = LazyLock::new(|| {
    const RATE: u32 = 44_100;
    const SECONDS: f32 = 1.4;
    // frequency in Hz, volume, how fast it fades
    const PARTIALS: [(f32, f32, f32); 4] =
        [(1318.5, 0.50, 3.2), (2637.0, 0.22, 5.0), (3951.0, 0.12, 8.0), (7040.0, 0.05, 16.0)];
    let samples = (0..(RATE as f32 * SECONDS) as u32).map(|i| {
        let t = i as f32 / RATE as f32;
        let wave: f32 =
            PARTIALS.iter().map(|&(f, v, d)| v * (-d * t).exp() * (std::f32::consts::TAU * f * t).sin()).sum();
        // no clicks at the start and at the end
        let edge = (t / 0.004).min(1.0) * ((SECONDS - t) / 0.1).min(1.0);
        (wave * edge * 0.55 * i16::MAX as f32) as i16
    });
    let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1u16, 1].map(u16::to_le_bytes).concat()); // PCM, mono
    wav.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
    wav.extend([2u16, 16].map(u16::to_le_bytes).concat()); // bytes per frame, bits per sample
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    wav
});

#[cfg(windows)]
pub fn play_chime() {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::Media::Audio::{SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    let Some(f) = dll::function("winmm.dll", c"PlaySoundW".as_ptr().cast()) else { return };
    // SAFETY: this is the documented type of PlaySoundW. With SND_MEMORY the pointer is a WAV image;
    // CHIME is never freed, as SND_ASYNC requires.
    unsafe {
        let play: unsafe extern "system" fn(*const u16, HMODULE, u32) -> i32 = std::mem::transmute(f);
        play(CHIME.as_ptr().cast(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

/// Windows looks for most libraries in the folder of the .exe first. That may be Downloads, where a file
/// with the name of a system library would run as part of the app. So only libraries that Windows always
/// takes from its own folder ("known DLLs") are linked as usual, and the others are loaded here.
#[cfg(windows)]
pub mod dll {
    use windows_sys::Win32::System::LibraryLoader::*;

    /// Call first: from then on, libraries that system code loads by name come only from System32 too.
    pub fn system_only() {
        // SAFETY: no pointers here.
        unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    }

    /// `name` is a zero-terminated string or a number. The library is never unloaded.
    pub fn function(library: &str, name: *const u8) -> Option<unsafe extern "system" fn() -> isize> {
        let library = super::registry::wide(library);
        // SAFETY: the library's name ends with a zero.
        unsafe {
            let lib = LoadLibraryExW(library.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if lib.is_null() { None } else { GetProcAddress(lib, name) }
        }
    }
}

/// Plays through the first player that is installed.
#[cfg(not(windows))]
pub fn play_chime() {
    std::thread::spawn(|| {
        let Some(path) = config_dir().map(|d| d.join("chime.wav")) else { return };
        if std::fs::write(&path, &*CHIME).is_err() {
            return;
        }
        for player in ["afplay", "pw-play", "paplay", "aplay"] {
            if std::process::Command::new(player).arg(&path).status().is_ok_and(|s| s.success()) {
                return;
            }
        }
    });
}

#[cfg(windows)]
pub mod registry {
    use std::io;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::*;

    /// Zero-terminated UTF-16.
    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Raw bytes of a value, from the current user's part of the registry or from the machine's.
    fn read(root: HKEY, key: &str, name: &str) -> Option<Vec<u8>> {
        let (key, name) = (wide(key), wide(name));
        let mut buf = vec![0u8; 4096];
        let mut len = buf.len() as u32;
        // SAFETY: `len` is the size of `buf`, both names end with a zero.
        let r = unsafe {
            RegGetValueW(root, key.as_ptr(), name.as_ptr(), RRF_RT_ANY, null_mut(), buf.as_mut_ptr().cast(), &mut len)
        };
        buf.truncate(len as usize);
        (r == ERROR_SUCCESS).then_some(buf)
    }

    pub fn read_user(key: &str, name: &str) -> Option<Vec<u8>> {
        read(HKEY_CURRENT_USER, key, name)
    }

    pub fn windows_build() -> u32 {
        let v = read(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber");
        let digits = v.unwrap_or_default().into_iter().filter(u8::is_ascii_digit).map(char::from);
        digits.collect::<String>().parse().unwrap_or(0)
    }

    /// Writes a string that `wide` has made.
    pub fn write_user(key: &str, name: &str, value: &[u16]) -> io::Result<()> {
        let (key, name) = (wide(key), wide(name));
        // SAFETY: the size is in bytes and includes the final zero.
        let r = unsafe {
            let size = size_of_val(value) as u32;
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), size)
        };
        if r == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(r as i32)) }
    }

    pub fn delete_user(key: &str, name: &str) -> io::Result<()> {
        // SAFETY: both strings end with a zero.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr()) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            e => Err(io::Error::from_raw_os_error(e as i32)),
        }
    }
}

#[cfg(windows)]
mod login {
    use super::registry::{delete_user, read_user, wide, write_user};
    use std::io;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Task Manager keeps here what the user has switched off: the first byte is then odd.
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "itscuptime";

    fn command() -> io::Result<Vec<u16>> {
        Ok(wide(&format!("\"{}\"", std::env::current_exe()?.display())))
    }

    pub fn enabled() -> bool {
        let switched_off = read_user(APPROVED, NAME).is_some_and(|v| v.first().is_some_and(|b| b % 2 == 1));
        read_user(RUN, NAME).is_some() && !switched_off
    }

    pub fn set(on: bool) -> io::Result<()> {
        if !on {
            return delete_user(RUN, NAME);
        }
        delete_user(APPROVED, NAME)?;
        write_user(RUN, NAME, &command()?)
    }

    /// The .exe may have been moved since launch at login was turned on.
    pub fn refresh() -> io::Result<()> {
        let command: Vec<u8> = command()?.into_iter().flat_map(u16::to_le_bytes).collect();
        if enabled() && read_user(RUN, NAME) != Some(command) { set(true) } else { Ok(()) }
    }
}

#[cfg(target_os = "linux")]
mod login {
    use std::io;
    use std::path::PathBuf;

    fn file() -> io::Result<PathBuf> {
        let dir = super::config_dir().ok_or(io::ErrorKind::NotFound)?;
        Ok(dir.with_file_name("autostart").join("itscuptime.desktop"))
    }

    pub fn enabled() -> bool {
        file().is_ok_and(|f| f.exists())
    }

    pub fn set(on: bool) -> io::Result<()> {
        let file = file()?;
        if !on {
            return if file.exists() { std::fs::remove_file(file) } else { Ok(()) };
        }
        std::fs::create_dir_all(file.parent().ok_or(io::ErrorKind::NotFound)?)?;
        // inside quotes, the desktop entry format wants these characters escaped, and % doubled
        let mut exe = String::new();
        for c in std::env::current_exe()?.display().to_string().chars() {
            match c {
                '"' | '`' | '$' | '\\' => exe.extend(['\\', '\\', c]),
                '%' => exe.push_str("%%"),
                _ => exe.push(c),
            }
        }
        std::fs::write(file, format!("[Desktop Entry]\nType=Application\nName=It's Cup Time\nExec=\"{exe}\"\n"))
    }

    pub fn refresh() -> io::Result<()> {
        if enabled() { set(true) } else { Ok(()) }
    }
}

/// On macOS the released app is the Swift one; this crate only runs its tests there.
#[cfg(target_os = "macos")]
mod login {
    pub fn enabled() -> bool {
        false
    }
    pub fn set(_: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    pub fn refresh() -> std::io::Result<()> {
        Ok(())
    }
}

pub use login::{enabled as login_enabled, refresh as refresh_login, set as set_login};

#[cfg(test)]
mod tests {
    #[test]
    fn chime_is_a_wav() {
        let wav = &*super::CHIME;
        assert_eq!((&wav[..4], &wav[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, wav.len() - 44);
        assert!(wav[44..].iter().any(|&b| b != 0));
    }
}
