// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Start the user's current video handler at a time without invoking a command shell.
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy)]
enum Player {
    Mpc,
    Vlc,
    Mpv,
    Pot,
}

fn identify(exe: &Path) -> Option<Player> {
    match exe.file_name()?.to_str()?.to_ascii_lowercase().as_str() {
        "mpc-be64.exe" | "mpc-be.exe" | "mpc-hc64.exe" | "mpc-hc.exe" => Some(Player::Mpc),
        "vlc.exe" => Some(Player::Vlc),
        "mpv.exe" => Some(Player::Mpv),
        "potplayermini64.exe" | "potplayermini.exe" => Some(Player::Pot),
        _ => None,
    }
}

fn resolve(path: &Path) -> Option<(Player, PathBuf)> {
    if !path.is_absolute()
        || arke_core::archive_path::in_archive(path)
        || arke_core::site::off_disk(path)
    {
        return None;
    }
    let exe = super::handler_exe(path)?;
    if !exe.is_absolute() {
        return None;
    }
    Some((identify(&exe)?, exe))
}

pub(super) fn available(path: &Path) -> bool {
    resolve(path).is_some()
}

fn command(player: Player, exe: &Path, path: &Path, ms: u64) -> Command {
    let mut cmd = Command::new(exe);
    let sec = ms / 1000;
    match player {
        Player::Mpc => cmd.arg(path).args(["/play", "/start"]).arg(ms.to_string()),
        Player::Vlc => cmd
            .arg(format!("--start-time={sec}.{:03}", ms % 1000))
            .arg(path),
        Player::Mpv => cmd
            .arg(format!("--start={sec}.{:03}", ms % 1000))
            .arg("--")
            .arg(path),
        Player::Pot => cmd.arg(path).arg(format!(
            "/seek={:02}:{:02}:{:02}.{:03}",
            sec / 3600,
            sec / 60 % 60,
            sec % 60,
            ms % 1000
        )),
    };
    cmd
}

pub(super) fn launch(path: &Path, ms: u64) -> bool {
    // Recheck in case the default changed while the preview was playing.
    let Some((player, exe)) = resolve(path) else {
        return false;
    };
    command(player, &exe, path, ms).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timed_arguments() {
        let path = Path::new(r"C:\動画 (a & b)\例.mp4");
        for (exe, args) in [
            (
                "MPC-BE64.exe",
                vec![path.to_str().unwrap(), "/play", "/start", "3723456"],
            ),
            (
                "mpc-hc.exe",
                vec![path.to_str().unwrap(), "/play", "/start", "3723456"],
            ),
            (
                "vlc.exe",
                vec!["--start-time=3723.456", path.to_str().unwrap()],
            ),
            (
                "mpv.exe",
                vec!["--start=3723.456", "--", path.to_str().unwrap()],
            ),
            (
                "PotPlayerMini64.exe",
                vec![path.to_str().unwrap(), "/seek=01:02:03.456"],
            ),
        ] {
            let exe = Path::new(exe);
            let cmd = command(identify(exe).unwrap(), exe, path, 3723456);
            assert_eq!(cmd.get_args().collect::<Vec<_>>(), args);
        }
        assert!(identify(Path::new("my-vlc.exe")).is_none());
    }
}
