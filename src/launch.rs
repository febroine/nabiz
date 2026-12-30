//! Launch intent and the Run command format (kept independent of Win32 for testing).

/// Only an interactive second launch should open the running instance's settings menu.
pub fn opens_existing_menu(args: &[String]) -> bool {
    !args.iter().skip(1).any(|arg| {
        ["/autostart", "/from-task", "/setup"].iter().any(|flag| arg.eq_ignore_ascii_case(flag))
    })
}

pub fn run_command(exe: &str) -> String {
    format!("\"{exe}\" /autostart")
}

/// Read the current format and the path-only format written by older Nabiz builds.
/// Returns (executable path, needs migration). Only accept the formats we own.
pub fn parse_run_command(command: &str) -> Option<(&str, bool)> {
    let command = command.trim();
    let (path, args) = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"')?
    } else {
        // Also tolerate an old, unquoted path, but not a command with other arguments.
        (command, "")
    };
    if path.is_empty() || !path.to_ascii_lowercase().ends_with(".exe") || path.contains('"') {
        return None;
    }
    if !args.is_empty() && !args.starts_with(char::is_whitespace) {
        return None;
    }
    let args = args.trim();
    if args.is_empty() {
        Some((path, true))
    } else if args.eq_ignore_ascii_case("/autostart") {
        Some((path, false))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn manual_launch_keeps_settings_access() {
        assert!(opens_existing_menu(&args(&["nabiz.exe"])));
        // argv[0] is an executable, not a launch flag.
        assert!(opens_existing_menu(&args(&["/autostart"])));
    }

    #[test]
    fn background_launches_never_request_the_menu() {
        for flag in ["/autostart", "/AUTOSTART", "/from-task", "/setup"] {
            assert!(!opens_existing_menu(&args(&["nabiz.exe", flag])));
        }
    }

    #[test]
    fn run_command_round_trip_and_legacy_migration() {
        for path in [r"C:\Program Files\Nabiz\nabiz.exe", r"C:\Users\Çağrı\Downloads\nabiz (1).EXE"] {
            assert_eq!(parse_run_command(&run_command(path)), Some((path, false)));
            assert_eq!(parse_run_command(&format!("\"{path}\"")), Some((path, true)));
            assert_eq!(parse_run_command(path), Some((path, true)));
        }
    }

    #[test]
    fn reject_unrecognized_run_commands() {
        for command in ["", "\"\"", "\"nabiz.exe", "\"nabiz.exe\" /setup", "nabiz.exe /setup", "\"nabiz.exe\"/autostart"] {
            assert_eq!(parse_run_command(command), None);
        }
    }
}
