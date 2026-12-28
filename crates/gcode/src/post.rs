//! slic3r/GUI/PostProcessor.cpp, Unix script handling. The host supplies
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

pub fn run_post_process_scripts(
    source: &mut PathBuf,
    make_copy: bool,
    host: &str,
    output: &mut String,
    c: &DynamicConfig,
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
            error(format!(
                "Failed making a temporary copy of G-code file {} before running a post-processing script: {e}",
                source.display()
            ))
        })?;
        copy
    } else {
        source.clone()
    };
    if !path.exists() {
        return Err(error("Post-processor can't find exported G-code file"));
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
            let shell = env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
            let command = format!("{script} '{}'", path.to_string_lossy().replace('\'', "'\\''"));
            let run = Command::new(shell)
                .arg("-c")
                .arg(command)
                .envs(vars.iter().map(|(k, v)| (k, v)))
                .env("SLIC3R_PP_HOST", host)
                .env("SLIC3R_PP_OUTPUT_NAME", &*output)
                .stdout(Stdio::inherit())
                .output()
                .map_err(error)?;
            if !run.status.success() {
                let mut message = format!(
                    "Post-processing script {script} on file {} failed.\nError code: {}",
                    path.display(),
                    run.status.code().unwrap_or(-1)
                );
                if !run.stderr.is_empty() {
                    message.push_str("\nOutput:\n");
                    message.push_str(&String::from_utf8_lossy(&run.stderr));
                }
                return Err(error(message));
            }
            if !path.exists() {
                return Err(error(format!(
                    "Post-processing script {script} failed.\n\nThe post-processing script is expected to change the G-code file {} in place, but the G-code file was deleted and likely saved under a new name.\nPlease adjust the post-processing script to change the G-code in place and consult the manual on how to optionally rename the post-processed G-code file.\n",
                    path.display()
                )));
            }
        }
        if sidecar.exists() {
            let text = fs::read_to_string(&sidecar).map_err(error)?;
            let name = text.split('\n').next().unwrap_or("");
            *output = if host == "File" {
                let p = Path::new(name);
                let dest = if p.file_name().is_some() && p.parent() == Some(Path::new("")) {
                    Path::new(output).parent().unwrap_or(Path::new("")).join(p)
                } else if p.is_absolute() && p.file_name().is_some() && !name.ends_with('/') {
                    p.to_owned()
                } else {
                    return Err(error("Unable to parse desired new path from output name file"));
                };
                let parent = dest.parent().unwrap_or(Path::new(""));
                if !parent.exists() {
                    return Err(error(format!("Output directory does not exist: {}", parent.display())));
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
        let command = r#"sh -c 'echo "$SLIC3R_PP_HOST" >> "$1"; echo updated.gcode > "$1.output_name"' sh"#;
        c.set("post_process", Value::Strings(vec![command.into()])).unwrap();
        let mut path = original.clone();
        let mut name = path.to_string_lossy().to_string();
        assert!(
            run_post_process_scripts(&mut path, true, "File", &mut name, &c, |_, _, _, _, _| unreachable!()).unwrap()
        );
        assert_eq!(path, original.with_added_extension("pp"));
        assert_eq!(Path::new(&name), dir.join("updated.gcode"));
        add_line_numbers(&path, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "N1 G1 X1\nN2 ; endFile\n");
        assert_eq!(fs::read_to_string(&original).unwrap(), "G1 X1\n; end");
        fs::remove_file(path).unwrap();
        fs::remove_file(original).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
