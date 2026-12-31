//! slic3r/GUI/PostProcessor.cpp. The host supplies
//! the slicing-pipeline plugin runner. Environment changes stay in the child.
use crate::GCodeError;
use orca_config::{DynamicConfig, Value};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn add_line_numbers(path: &Path, enabled: bool) -> io::Result<()> {
    if !enabled || !path.exists() {
        return Ok(());
    }
    let input = fs::read(path)?;
    let mut out = Vec::with_capacity(input.len());
    for (i, line) in input.split_inclusive(|&b| b == b'\n').enumerate() {
        write!(out, "N{} ", i + 1)?;
        out.extend_from_slice(line);
        if !line.ends_with(b"\n") {
            out.push(b'\n');
        }
    }
    fs::write(path, out)
}
fn strings<'a>(c: &'a DynamicConfig, key: &str) -> &'a [String] {
    if let Some(Value::Strings(v)) = c.get(key).map(|o| &o.value) { v } else { &[] }
}
fn error(e: impl std::fmt::Display) -> GCodeError {
    GCodeError(e.to_string())
}

type Words<'a> = &'a dyn Fn(&str) -> String;
/// A translated message with its values. A value is never searched for placeholders.
fn say(tr: Words<'_>, text: &str, values: &[&dyn std::fmt::Display]) -> GCodeError {
    let text = tr(text);
    let mut parts = text.split('%');
    let mut out = parts.next().unwrap_or_default().to_owned();
    let mut open = false;
    for part in parts {
        match part.parse::<usize>().ok().and_then(|n| values.get(n.wrapping_sub(1))) {
            Some(value) if !open => {
                out += &value.to_string();
                open = true;
            }
            _ => {
                if !open {
                    out.push('%');
                }
                out += part;
                open = false;
            }
        }
    }
    GCodeError(out)
}

/// The shell of the user runs the script with the G-code file as the last argument.
#[cfg(not(windows))]
fn script_command(script: &str, path: &Path, _: Words<'_>) -> Result<Command, GCodeError> {
    let shell = env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let mut command = Command::new(shell);
    command.arg("-c").arg(format!("{script} '{}'", path.to_string_lossy().replace('\'', "'\\''")));
    Ok(command)
}
/// Perl scripts run with the bundled interpreter, batch files with cmd.exe and all others directly.
#[cfg(windows)]
fn script_command(script: &str, path: &Path, tr: Words<'_>) -> Result<Command, GCodeError> {
    use std::os::windows::process::CommandExt;
    let mut arguments = split_arguments(script);
    let program = arguments.remove(0);
    if !Path::new(&program).exists() {
        return Err(say(tr, "The configured post-processing script does not exist: %1%", &[&program]));
    }
    let lower = program.to_ascii_lowercase();
    let mut command = if lower.ends_with(".pl") {
        let perl = env::current_exe().map_err(error)?.with_file_name("perl").join("perl.exe");
        if !perl.exists() {
            return Err(say(tr, "Perl interpreter %1% does not exist.", &[&perl.display()]));
        }
        Command::new(perl)
    } else if lower.ends_with(".bat") {
        let mut shell = Command::new("cmd.exe");
        shell.raw_arg("/C");
        shell
    } else {
        Command::new(&program)
    };
    if lower.ends_with(".pl") || lower.ends_with(".bat") {
        command.raw_arg(quote_argument(&program));
    }
    for argument in arguments {
        command.raw_arg(quote_argument(&argument));
    }
    command.raw_arg(quote_argument(&path.to_string_lossy()));
    Ok(command)
}
/// `CommandLineToArgvW`
#[cfg(any(windows, test))]
fn split_arguments(line: &str) -> Vec<String> {
    // The first word ends at the next quote or blank, and backslashes in it mean nothing.
    let (first, mut rest) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => line.split_at(line.find([' ', '\t']).unwrap_or(line.len())),
    };
    let mut out = vec![first.to_owned()];
    loop {
        rest = rest.trim_start_matches([' ', '\t']);
        if rest.is_empty() {
            return out;
        }
        let (mut word, mut quoted) = (String::new(), false);
        let mut chars = rest.char_indices().peekable();
        let mut end = rest.len();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => {
                    let mut count = 1;
                    while chars.next_if(|&(_, c)| c == '\\').is_some() {
                        count += 1
                    }
                    if chars.peek().is_some_and(|&(_, c)| c == '"') {
                        word.extend(std::iter::repeat_n('\\', count / 2));
                        if count % 2 == 1 {
                            chars.next();
                            word.push('"')
                        }
                    } else {
                        word.extend(std::iter::repeat_n('\\', count))
                    }
                }
                '"' if quoted && chars.next_if(|&(_, c)| c == '"').is_some() => word.push('"'),
                '"' => quoted = !quoted,
                ' ' | '\t' if !quoted => {
                    end = i;
                    break;
                }
                _ => word.push(c),
            }
        }
        out.push(word);
        rest = &rest[end..]
    }
}
/// `quote_argv_winapi`
#[cfg(any(windows, test))]
fn quote_argument(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '\x0b', '"']) {
        return argument.into();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in argument.chars() {
        if c == '\\' {
            backslashes += 1;
            continue;
        }
        let count = if c == '"' { backslashes * 2 + 1 } else { backslashes };
        out.extend(std::iter::repeat_n('\\', count));
        backslashes = 0;
        out.push(c)
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

pub fn run_post_process_scripts(
    source: &mut PathBuf,
    make_copy: bool,
    host: &str,
    output: &mut String,
    c: &DynamicConfig,
    tr: Words<'_>,
    plugins: impl FnOnce(&[String], &Path, &str, &str, &DynamicConfig) -> Result<(), GCodeError>,
) -> Result<bool, GCodeError> {
    let scripts = strings(c, "post_process");
    let capabilities = strings(c, "slicing_pipeline_plugin");
    if scripts.is_empty() && capabilities.is_empty() {
        return Ok(false);
    }
    let path = if make_copy {
        let copy = source.with_added_extension("pp");
        if copy.exists() {
            fs::remove_file(&copy).map_err(error)?;
        }
        fs::copy(&*source, &copy).map_err(|e| {
            say(
                tr,
                "Failed making a temporary copy of G-code file %1% before running a post-processing script: %2%",
                &[&source.display(), &e],
            )
        })?;
        copy
    } else {
        source.clone()
    };
    if !path.exists() {
        return Err(say(tr, "Post-processor can't find exported G-code file", &[]));
    }
    let sidecar = path.with_added_extension("output_name");
    let result = (|| {
        if sidecar.exists() {
            fs::remove_file(&sidecar).map_err(error)?;
        }
        let mut vars = Vec::new();
        for (key, v) in c.iter() {
            vars.push((format!("SLIC3R_{}", key.to_ascii_uppercase()), v.serialize().map_err(error)?));
        }
        for script in scripts.iter().flat_map(|s| s.split(['\r', '\n'])).map(str::trim).filter(|s| !s.is_empty()) {
            let run = script_command(script, &path, tr)?
                .envs(vars.iter().map(|(k, v)| (k, v)))
                .env("SLIC3R_PP_HOST", host)
                .env("SLIC3R_PP_OUTPUT_NAME", &*output)
                .stdout(Stdio::inherit())
                .output()
                .map_err(error)?;
            if !run.status.success() {
                let code = run.status.code().unwrap_or(-1);
                let (output, file) = (String::from_utf8_lossy(&run.stderr), path.display());
                let text = if output.is_empty() {
                    "Post-processing script %1% on file %2% failed.\nError code: %3%"
                } else {
                    "Post-processing script %1% on file %2% failed.\nError code: %3%\nOutput:\n%4%"
                };
                return Err(say(tr, text, &[&script, &file, &code, &output]));
            }
            if !path.exists() {
                return Err(say(
                    tr,
                    "Post-processing script %1% failed.\n\nThe post-processing script is expected to change the G-code file %2% in place, but the G-code file was deleted and likely saved under a new name.\nPlease adjust the post-processing script to change the G-code in place and consult the manual on how to optionally rename the post-processed G-code file.\n",
                    &[&script, &path.display()],
                ));
            }
        }
        // "run_post_process_scripts: " is written before the message, but not translated.
        let unread = |e: GCodeError| {
            let text = "Failed reading a file %1% carrying the final name / path of a G-code file: %2%";
            error(format!("run_post_process_scripts: {}", say(tr, text, &[&sidecar.display(), &e.0]).0))
        };
        if sidecar.exists() {
            let text = fs::read_to_string(&sidecar).map_err(|e| unread(error(e)))?;
            let name = text.split('\n').next().unwrap_or("");
            // The original reads the file in the text mode of Windows.
            let name = if cfg!(windows) { name.strip_suffix('\r').unwrap_or(name) } else { name };
            *output = if host == "File" {
                let p = Path::new(name);
                let dest = if p.file_name().is_some() && p.parent() == Some(Path::new("")) {
                    Path::new(output).parent().unwrap_or(Path::new("")).join(p)
                } else if p.is_absolute() && p.file_name().is_some() && !name.ends_with('/') {
                    p.to_owned()
                } else {
                    return Err(unread(say(tr, "Unable to parse desired new path from output name file", &[])));
                };
                let parent = dest.parent().unwrap_or(Path::new(""));
                if !parent.exists() {
                    return Err(unread(say(tr, "Output directory does not exist: %1%", &[&parent.display()])));
                }
                dest.to_string_lossy().into_owned()
            } else {
                name.to_owned()
            };
            fs::remove_file(&sidecar).map_err(error)?;
        }
        if !capabilities.is_empty() {
            plugins(capabilities, &path, host, output, c)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&sidecar);
        if make_copy {
            let _ = fs::remove_file(&path);
        }
        return Err(e);
    }
    *source = path;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn working_copy_and_sidecar() {
        let dir = env::temp_dir().join(format!("orca-post-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let original = dir.join("test's.gcode");
        fs::write(&original, "G1 X1\n; end").unwrap();
        let mut c = DynamicConfig::new(&orca_config::defs::PRINT_CONFIG);
        let command = if cfg!(windows) {
            let script = dir.join("post process.bat");
            fs::write(&script, "@echo %SLIC3R_PP_HOST%>>%2\r\n@echo updated.gcode>\"%~2.output_name\"\r\n").unwrap();
            format!("\"{}\" first", script.display())
        } else {
            r#"sh -c 'echo "$SLIC3R_PP_HOST" >> "$1"; echo updated.gcode > "$1.output_name"' sh"#.into()
        };
        c.set("post_process", Value::Strings(vec![command])).unwrap();
        let mut path = original.clone();
        let mut name = path.to_string_lossy().to_string();
        assert!(
            run_post_process_scripts(&mut path, true, "File", &mut name, &c, &str::to_owned, |_, _, _, _, _| {
                unreachable!()
            })
            .unwrap()
        );
        assert_eq!(path, original.with_added_extension("pp"));
        assert_eq!(Path::new(&name), dir.join("updated.gcode"));
        add_line_numbers(&path, true).unwrap();
        let end = if cfg!(windows) { "\r\n" } else { "\n" };
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("N1 G1 X1\nN2 ; endFile{end}"));
        assert_eq!(fs::read_to_string(&original).unwrap(), "G1 X1\n; end");
        fs::remove_file(path).unwrap();
        fs::remove_file(original).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn messages_hold_values_as_they_are() {
        let said = |text: &str| say(&str::to_owned, text, &[&"100%2%", &7]).0;
        assert_eq!(said("%1% on %2% of 5% (%3%)"), "100%2% on 7 of 5% (%3%)");
        assert_eq!(said("%2%%1%"), "7100%2%");
    }
    #[test]
    fn windows_command_lines() {
        assert_eq!(
            split_arguments(r#""C:\My scripts\a.exe" -x "b c" d\"e "f\\" g\\h"#),
            [r"C:\My scripts\a.exe", "-x", "b c", "d\"e", r"f\", r"g\\h"]
        );
        assert_eq!(split_arguments(r"C:\a.exe"), [r"C:\a.exe"]);
        // Quoting and splitting undo each other.
        for text in ["", "a", "a b", r"C:\a b\", r#"say "hi""#, r#"\\" x"#, "tab\there", r"\\server\x"] {
            assert_eq!(split_arguments(&format!("p {}", quote_argument(text))), ["p", text]);
        }
    }
}
