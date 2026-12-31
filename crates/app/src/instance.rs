//! Messages between running copies of the program, so that there is only one window.

use interprocess::local_socket::{ListenerOptions, Name, prelude::*};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Window,
    Tray,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    /// Only checks whether somebody is there.
    Ping,
    /// Bring the window to the front.
    Front,
    /// The same, with the most recent play.
    Latest,
    Open(PathBuf),
    /// The settings changed.
    Reload,
    Quit,
}

/// Each user and settings folder has its own copy.
fn name(role: Role) -> io::Result<Name<'static>> {
    let mut hasher = DefaultHasher::new();
    dirs::config_dir().hash(&mut hasher);
    let role = match role {
        Role::Window => "window",
        Role::Tray => "tray",
    };
    let name = format!("rewind-rs-{:016x}-{role}", hasher.finish());
    #[cfg(unix)]
    {
        use interprocess::local_socket::GenericFilePath;
        // Only the user can enter these folders, unlike the temporary one.
        let folder = dirs::runtime_dir()
            .or_else(dirs::cache_dir)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "there is no folder for sockets"))?;
        std::fs::create_dir_all(&folder)?;
        folder.join(name + ".sock").to_fs_name::<GenericFilePath>()
    }
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        name.to_ns_name::<GenericNamespaced>()
    }
}

/// Returns whether there was a copy with that role to receive it.
pub fn send(role: Role, message: &Message) -> bool {
    let attempt = || -> io::Result<()> {
        let mut stream = LocalSocketStream::connect(name(role)?)?;
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        stream.write_all(&line)?;
        // Waits for the answer, so that a copy that is closing does not swallow the message.
        let mut answer = [0];
        stream.read_exact(&mut answer)
    };
    attempt().is_ok()
}

/// Receives messages in another thread. Fails if another copy already has the role.
pub fn listen(role: Role, handle: impl Fn(Message) + Send + 'static) -> io::Result<()> {
    if send(role, &Message::Ping) {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    // Nobody answered, so if there is a socket it was left behind by a crash.
    let listener = ListenerOptions::new().name(name(role)?).try_overwrite(true).create_sync()?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            if reader.by_ref().take(64 * 1024).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(message) = serde_json::from_str(&line) else { continue };
            let _ = reader.get_mut().write_all(b"!");
            if message != Message::Ping {
                handle(message);
            }
        }
    });
    Ok(())
}

/// What to run to start another copy. An AppImage is only unpacked while it runs, so in that case
/// it is the package. The variables may also come from another AppImage that started this program.
fn program(exe: PathBuf, unpacked: Option<OsString>, package: Option<OsString>) -> PathBuf {
    match (unpacked, package) {
        (Some(unpacked), Some(package)) if exe.starts_with(&unpacked) => package.into(),
        _ => exe,
    }
}

/// Starts another copy that outlives this one.
pub fn spawn(argument: Option<&str>) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let mut command =
        Command::new(program(std::env::current_exe()?, std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE")));
    command.args(argument).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Closing the terminal or pressing Ctrl+C there must not reach it.
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    std::thread::spawn(move || _ = child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_copy_of_an_appimage_starts_from_the_package() {
        let program = |exe: &str, unpacked: &str| {
            program(exe.into(), Some(unpacked.into()), Some("/home/a/rewind.AppImage".into()))
        };
        assert_eq!(
            program("/tmp/.mount_a/usr/bin/rewind-rs", "/tmp/.mount_a"),
            PathBuf::from("/home/a/rewind.AppImage")
        );
        assert_eq!(program("/usr/bin/rewind-rs", "/tmp/.mount_other"), PathBuf::from("/usr/bin/rewind-rs"));
    }
}
