use anyhow::Result;
use clap::{Parser, Subcommand};
use std::time::Duration;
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
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let path = db::db_path()?;
    match cli.cmd {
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
        Cmd::Sync { watch, interval } => {
            let amp = Amp::from_env()?;
            let mut conn = db::open_writable(&path)?;
            loop {
                match sync::sync(&mut conn, &amp) {
                    Ok(r) => eprintln!(
                        "synced {} threads, exported {}, {} events",
                        r.total, r.exported, r.events
                    ),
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
