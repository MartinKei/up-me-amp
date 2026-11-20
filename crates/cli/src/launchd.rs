use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::io;
use std::path::Path;

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Agent<'a> {
    label: &'a str,
    program_arguments: [&'a str; 5],
    environment_variables: Environment<'a>,
    standard_error_path: &'a str,
    run_at_load: bool,
    keep_alive: bool,
}

#[derive(Serialize)]
struct Environment<'a> {
    #[serde(rename = "UMA_AMP_BIN")]
    amp: &'a str,
    #[serde(rename = "UMA_DB")]
    db: &'a str,
}

pub fn write_plist(label: &str, amp: &Path, db: &Path, log: &Path, interval: u64) -> Result<()> {
    ensure!(
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)),
        "invalid LaunchAgent label"
    );
    let uma = std::env::current_exe().context("cannot find the current uma executable")?;
    let interval = interval.to_string();
    let agent = Agent {
        label,
        program_arguments: [
            path_string(&uma, "uma")?,
            "sync",
            "--watch",
            "--interval",
            &interval,
        ],
        environment_variables: Environment {
            amp: path_string(amp, "Amp")?,
            db: path_string(db, "database")?,
        },
        standard_error_path: path_string(log, "log")?,
        run_at_load: true,
        keep_alive: true,
    };
    plist::to_writer_xml(io::stdout().lock(), &agent).context("cannot write LaunchAgent plist")
}

fn path_string<'a>(path: &'a Path, name: &str) -> Result<&'a str> {
    ensure!(path.is_absolute(), "{name} path must be absolute");
    path.to_str()
        .with_context(|| format!("{name} path must be UTF-8"))
}
