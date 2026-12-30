//! Optional sign-in launch for this Windows account.
use std::{io, os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{Foundation::ERROR_FILE_NOT_FOUND, System::Registry::*},
    core::{PCWSTR, w},
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("FastKey");

fn command(path: &Path) -> io::Result<Vec<u16>> {
    let quote = b'"' as u16;
    let cmd: Vec<u16> = std::iter::once(quote)
        .chain(path.as_os_str().encode_wide())
        .chain([quote, 0])
        .collect();
    if cmd.len() > 260 {
        return Err(io::Error::other(
            "Путь к FastKey.exe слишком длинный для автозапуска. Переместите программу ближе к корню диска.",
        ));
    }
    Ok(cmd)
}

fn read(key: PCWSTR) -> io::Result<Option<Vec<u16>>> {
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status.is_err() {
        return Err(io::Error::from_raw_os_error(status.0 as i32));
    }
    buffer.truncate(size as usize / 2);
    Ok(Some(buffer))
}

fn toggle_at(key: PCWSTR, path: &Path) -> io::Result<()> {
    let command = command(path)?;
    let enable = read(key)?.as_ref() != Some(&command);
    let status = unsafe {
        if enable {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                NAME,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key, NAME)
        }
    };
    if status.is_err() {
        return Err(io::Error::from_raw_os_error(status.0 as i32));
    }
    if (read(key)?.as_ref() == Some(&command)) != enable {
        return Err(io::Error::other("Windows не сохранила изменение."));
    }
    Ok(())
}

pub fn enabled() -> io::Result<bool> {
    let Some(value) = read(RUN)? else {
        return Ok(false);
    };
    Ok(value == command(&std::env::current_exe()?)?)
}
pub fn toggle() -> io::Result<()> {
    toggle_at(RUN, &std::env::current_exe()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;

    #[test]
    fn startup_round_trip_in_temporary_key() {
        let name = HSTRING::from(format!(
            "Software\\FastKeyTest-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let key = PCWSTR(name.as_ptr());
        let path = Path::new(r"C:\Мои приложения\FastKey.exe");
        assert!(read(key).unwrap().is_none());
        toggle_at(key, path).unwrap();
        let data = read(key).unwrap().unwrap();
        assert_eq!(
            String::from_utf16(&data).unwrap(),
            "\"C:\\Мои приложения\\FastKey.exe\"\0"
        );
        let moved = Path::new(r"C:\Apps\FastKey.exe");
        toggle_at(key, moved).unwrap();
        assert_eq!(read(key).unwrap(), Some(command(moved).unwrap()));
        toggle_at(key, moved).unwrap();
        assert!(read(key).unwrap().is_none());
        unsafe {
            RegDeleteKeyW(HKEY_CURRENT_USER, key).ok().unwrap();
        }
    }
}
