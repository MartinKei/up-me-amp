mod delta;
mod hooks;
mod launchd;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uma_core::{amp::Amp, db, sync};

#[derive(Parser)]
#[command(
    name = "uma",
    about = "Query and sync the local up-me-amp thread database"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List threads (active threads by default)
    Ls {
        #[arg(long, conflicts_with = "all")]
        archived: bool,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        state: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Show one thread as JSON
    Get { id: String },
    /// Poll Amp and write the result into the database
    Sync {
        #[arg(long)]
        watch: bool,
        /// Seconds between two passes in --watch mode
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..))]
        interval: u64,
        /// Run hooks from this trusted TOML file after each commit
        #[arg(long)]
        hooks: Option<PathBuf>,
        /// Export only changed threads between full passes, with hints from `amp top --stream-jsonl`
        #[arg(long, requires = "watch")]
        delta: bool,
        /// Seconds between two full passes in --delta mode [default: 300]
        #[arg(long, requires = "delta", value_parser = clap::value_parser!(u64).range(1..))]
        reconcile_interval: Option<u64>,
    },
    /// Generate a macOS LaunchAgent plist without loading it
    Launchd {
        #[command(subcommand)]
        cmd: LaunchdCmd,
    },
}

#[derive(Subcommand)]
enum LaunchdCmd {
    /// Write the plist to stdout
    Plist {
        #[arg(long, default_value = "dev.up-me-amp.sync")]
        label: String,
        #[arg(long)]
        amp_bin: PathBuf,
        #[arg(long)]
        log: PathBuf,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..))]
        interval: u64,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let path = db::db_path()?;
    match cli.cmd {
        Cmd::Launchd {
            cmd:
                LaunchdCmd::Plist {
                    label,
                    amp_bin,
                    log,
                    interval,
                },
        } => {
            launchd::write_plist(&label, &amp_bin, &path, &log, interval)?;
        }
        Cmd::Ls {
            archived,
            all,
            state,
            json,
        } => {
            let conn = db::open_read_only(&path)?;
            let filter = if all { None } else { Some(archived) };
            let threads = db::list(&conn, filter, state.as_deref())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&threads)?);
            } else {
                for t in threads {
                    let state = t.agent_state.as_deref().unwrap_or("-");
                    println!("{:<18} {:<40} {}", state, t.id, t.title);
                }
            }
        }
        Cmd::Get { id } => {
            let conn = db::open_read_only(&path)?;
            match db::get(&conn, &id)? {
                Some(t) => println!("{}", serde_json::to_string_pretty(&t)?),
                None => anyhow::bail!("thread {id} is not in the database"),
            }
        }
        Cmd::Sync {
            watch,
            interval,
            hooks,
            delta,
            reconcile_interval,
        } => {
            let hooks = hooks.as_deref().map(hooks::Hooks::load).transpose()?;
            let amp = Amp::from_env()?;
            let mut conn = db::open_writable(&path)?;
            // --delta: the stream only selects threads; lists and exports decide all values.
            let stream = delta
                .then(|| delta::TopStream::start(amp.bin.clone(), Duration::from_secs(interval)));
            let reconcile = Duration::from_secs(reconcile_interval.unwrap_or(300));
            let mut last_full: Option<Instant> = None;
            let no_hints = HashSet::new();
            loop {
                let started = Instant::now();
                // A full pass first, after the reconcile interval since the last successful
                // full pass, and while the stream is not usable.
                let (taken, full) = match &stream {
                    None => (None, true),
                    Some(s) => {
                        let hints = s.hints.lock().unwrap();
                        let due =
                            last_full.is_none_or(|at| started.duration_since(at) >= reconcile);
                        (Some(hints.take()), due || !hints.usable())
                    }
                };
                let pass = if full {
                    sync::Pass::Full
                } else {
                    sync::Pass::Routine {
                        hints: taken.as_ref().map_or(&no_hints, |t| &t.ids),
                    }
                };
                let result = match &hooks {
                    Some(hooks) => sync::sync_pass(
                        &mut conn,
                        &amp,
                        pass,
                        Some(&mut |event: &sync::Event| hooks.dispatch(event)),
                    ),
                    None => sync::sync_pass(&mut conn, &amp, pass, None),
                };
                match result {
                    Ok(r) => {
                        // Only a successful pass consumes hints and moves the full deadline.
                        if let (Some(s), Some(t)) = (&stream, &taken) {
                            s.hints.lock().unwrap().consume(t, full);
                            if full {
                                last_full = Some(started);
                            }
                        }
                        let mode = match (&stream, full) {
                            (None, _) => "",
                            (Some(_), true) => " (full)",
                            (Some(_), false) => " (delta)",
                        };
                        eprintln!(
                            "synced {} threads, exported {}, {} events{mode}",
                            r.total, r.exported, r.events
                        );
                    }
                    Err(e) if watch => eprintln!("sync failed, retry in {interval}s: {e:#}"),
                    Err(e) => return Err(e),
                }
                if !watch {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_secs(interval));
            }
        }
    }
    Ok(())
}
