use std::{
    ffi::OsString,
    path::PathBuf,
    process::Command,
};

/// Resolve the existing C++ CLI without hard-coding an installation layout.
///
/// Packaged builds place rip.exe alongside the GUI on Windows. On Linux the
/// CLI is normally installed in /usr/bin and is found through PATH. Developers
/// can override either layout with RIP_BACKEND_PATH.
fn backend_executable() -> OsString {
    if let Some(path) = std::env::var_os("RIP_BACKEND_PATH") {
        return path;
    }

    let executable_name = if cfg!(windows) { "rip.exe" } else { "rip" };

    if let Ok(current_executable) = std::env::current_exe() {
        if let Some(directory) = current_executable.parent() {
            let sibling = directory.join(executable_name);
            if sibling.is_file() {
                return sibling.into_os_string();
            }
        }
    }

    OsString::from(executable_name)
}

/// Execute one of the existing C++ CLI operations.
///
/// The argument list is passed as OS strings instead of being joined into a
/// shell command, so spaces and non-ASCII path names remain safe.
pub fn execute(arguments: &[OsString]) -> Result<String, String> {
    let executable = backend_executable();

    let output = Command::new(&executable)
        .args(arguments)
        .output()
        .map_err(|error| {
            format!(
                "Could not start the C++ RIP backend ({}): {error}\n\n                 Make sure rip is installed and available on PATH, or set                  RIP_BACKEND_PATH to its full executable path.",
                PathBuf::from(&executable).display()
            )
        })?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();

    let mut message = String::new();

    if !stdout.is_empty() {
        message.push_str(&stdout);
    }

    if !stderr.is_empty() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str(&stderr);
    }

    if output.status.success() {
        if message.is_empty() {
            Ok("Operation completed successfully.".to_owned())
        } else {
            Ok(message)
        }
    } else {
        if message.is_empty() {
            message = format!(
                "The C++ backend exited with status {}.",
                output
                    .status
                    .code()
                    .map_or_else(|| "unknown".to_owned(), |code| code.to_string())
            );
        }
        Err(message)
    }
}
