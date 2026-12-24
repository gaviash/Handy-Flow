//! Plan 10: the file and branch names of the project open in VS Code or in a
//! terminal, so a dictation writes them right. Names only, never a file's
//! contents; kept in memory; nothing here makes a dictation wait.

mod heard;
mod index;
mod root;

/// A program that opens no console window.
fn hidden(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(all(test, windows))]
fn junction(link: &std::path::Path, to: &std::path::Path) {
    let done = hidden("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link, to])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}
