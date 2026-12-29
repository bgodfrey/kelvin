// Port of wxWidgets 3.2.8 src/common/cmdline.cpp (ConvertStringToArgs, wxCMD_LINE_SPLIT_UNIX), src/unix/utilsunx.cpp and src/msw/utilsexc.cpp (wxExecute of a command string).
// wxWidgets is licensed under the wxWindows Library Licence, Version 3.1.

use std::process::Command;

#[cfg(any(not(windows), test))]
fn split(command: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    let mut rest = command.chars().peekable();
    loop {
        while rest.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
        if rest.peek().is_none() {
            return arguments;
        }
        let mut argument = String::new();
        let (mut escaped, mut quote) = (false, None);
        for c in rest.by_ref() {
            if escaped {
                escaped = false;
            } else {
                match quote {
                    Some(open) if c == open => {
                        quote = None;
                        continue;
                    }
                    Some(_) => {}
                    None if matches!(c, '\'' | '"') => {
                        quote = Some(c);
                        continue;
                    }
                    None if matches!(c, ' ' | '\t') => break,
                    None => {}
                }
                escaped = c == '\\';
                if escaped {
                    continue;
                }
            }
            argument.push(c);
        }
        arguments.push(argument);
    }
}

#[cfg(not(windows))]
pub fn command(line: &str) -> Option<Command> {
    let mut arguments = split(line).into_iter();
    let mut command = Command::new(arguments.next()?);
    command.args(arguments);
    Some(command)
}

// Forced by Windows: CreateProcess takes one command line, and an unquoted program path ends at the first blank that completes a file name.
#[cfg(any(windows, test))]
fn module_and_rest(line: &str) -> Option<(&str, &str)> {
    const BLANK: [char; 2] = [' ', '\t'];
    let line = line.trim_start_matches(BLANK);
    if line.is_empty() {
        return None;
    }
    if let Some(quoted) = line.strip_prefix('"') {
        let (program, rest) = quoted.split_once('"').unwrap_or((quoted, ""));
        return Some((program, rest.trim_start_matches(BLANK)));
    }
    let runs = |end: usize| {
        let path = std::path::Path::new(&line[..end]);
        path.is_file() || path.extension().is_none() && path.with_extension("exe").is_file()
    };
    let end = line.match_indices(BLANK).map(|(at, _)| at).chain([line.len()]).find(|&at| runs(at)).unwrap_or_else(|| line.find(BLANK).unwrap_or(line.len()));
    Some((&line[..end], line[end..].trim_start_matches(BLANK)))
}

#[cfg(windows)]
pub fn command(line: &str) -> Option<Command> {
    use std::os::windows::process::CommandExt;
    let (program, rest) = module_and_rest(line)?;
    let mut command = Command::new(program);
    command.raw_arg(rest);
    Some(command)
}

// Forced by Windows: a console program that an app without a console starts opens a window of its own, and that window takes the focus.
pub fn without_a_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_split_into_arguments_as_wx_does_it() {
        assert_eq!(split("open  -R \"/a b/$(id)/`x`;y.kicad_sym\""), ["open", "-R", "/a b/$(id)/`x`;y.kicad_sym"]);
        assert_eq!(split("a\\ b 'c d' e\\\\f --x=\"y 'z'\" \"q\\\"r\" \"\""), ["a b", "c d", "e\\f", "--x=y 'z'", "q\"r", ""]);
        assert!(split(" \t ").is_empty());
    }

    #[test]
    fn the_program_of_a_windows_command_line_is_the_quoted_text_or_the_first_file_it_names() {
        let folder = crate::test_ref::scratch("module");
        std::fs::create_dir_all(folder.join("a b")).unwrap();
        let tool = folder.join("a b").join("tool.exe");
        std::fs::write(&tool, "").unwrap();
        let tool = tool.to_string_lossy().into_owned();
        let bare = tool.trim_end_matches(".exe");
        assert_eq!(module_and_rest(&format!("\"{tool}\"  \"x y\" z")), Some((tool.as_str(), "\"x y\" z")));
        assert_eq!(module_and_rest(&format!("{tool} \"x\"")), Some((tool.as_str(), "\"x\"")));
        assert_eq!(module_and_rest(&format!("{bare} x")), Some((bare, "x")));
        assert_eq!(module_and_rest("python \"s.py\" a&b"), Some(("python", "\"s.py\" a&b")));
        assert_eq!(module_and_rest("  "), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_with_shell_syntax_reaches_the_program_as_it_is_and_runs_nothing() {
        let folder = crate::test_ref::scratch("no-shell");
        let literal = folder.join("$(echo ran) `echo ran` $HOME");
        let status = command(&format!("touch \"{}\"", literal.display())).unwrap().status().unwrap();
        let made: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path()).collect();
        let _ = std::fs::remove_dir_all(&folder);
        assert!(status.success());
        assert_eq!(made, [literal]);
    }
}
