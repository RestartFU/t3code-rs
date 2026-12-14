mod fast;
mod front;
mod handoff;
mod state;
mod upstream;
mod ws;

use std::ffi::OsString;
use std::process::ExitCode;

use anyhow::{Context, Result};

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("T3CODE_DAEMON_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("t3code-daemon: {error}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(run()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("t3code-daemon: {error:#}");
            ExitCode::from(1)
        }
    }
}

async fn run() -> Result<ExitCode> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && (args[0] == "--version" || args[0] == "-v") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    let (upstream_program, args) = split_args(args).await?;
    let child = upstream::spawn(&upstream_program, &args).context("starting the T3 Code server")?;
    upstream::supervise(child).await
}

async fn split_args(mut args: Vec<OsString>) -> Result<(OsString, Vec<OsString>)> {
    let Some(first) = args.first().and_then(|arg| arg.to_str()) else {
        return Ok((upstream::default_program().await?, args));
    };
    if first == "--upstream" {
        anyhow::ensure!(
            args.len() >= 2,
            "--upstream needs the path of the T3 Code server"
        );
        let program = args.remove(1);
        args.remove(0);
        return Ok((program, args));
    }
    if let Some(program) = first.strip_prefix("--upstream=") {
        let program = OsString::from(program);
        args.remove(0);
        return Ok((program, args));
    }
    Ok((upstream::default_program().await?, args))
}
