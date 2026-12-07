//! The SAS launcher: a window over the larp-amd-fix package that sets the
//! package's options (`options.ini`), the game's layer settings
//! (`data\<title>\settings.ini`, the F10 menu's file) and the keyboard and
//! mouse controls (`%LOCALAPPDATA%\sas\controls.ini`), then starts the game
//! as `series-x.cmd` or `series-s.cmd` would, from a console of its own.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod ini;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    window::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("the SAS launcher runs on Windows only");
}
