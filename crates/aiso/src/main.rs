//! AISO command-line entry point.
//!
//! Slice 0 exposes the walking skeleton only: capture a sample, inspect
//! history, or apply retention. No command modifies the operating system.

use std::path::PathBuf;
use std::process::ExitCode;

use aiso::pipeline::{purge_before, render_report, run_once_with_power};
use aiso_core::Config;
use aiso_memory::Store;
use aiso_telemetry::{SysinfoSource, now_unix_ms};
use aiso_windows_adapter::power_status;
use aiso_workload::{WorkloadClassifier, WorkloadFeatures, WorkloadModel, rule_based};

const USAGE: &str = "\
AISO - Adaptive AI System Optimizer (slice 3)

USAGE:
    aiso [OPTIONS] <COMMAND>

COMMANDS:
    sample              Capture one telemetry sample and store it
    watch               Capture samples in the foreground until stopped
    classify            Sample once and show the workload classification
    report              Show recent telemetry samples
    info                Show hardware inventory and power status
    export              Export memory, telemetry and activity as JSON
    delete-data         Delete all locally stored data (requires --yes)
    purge               Delete samples older than --before-ms
    help                Show this help

OPTIONS:
    --db <PATH>         SQLite database path [default: %LOCALAPPDATA%\\AISO\\aiso.db]
    --limit <N>         Max rows for `report` [default: 20]
    --interval <SECS>   Sampling interval for `watch` [default: 5]
    --duration <SECS>   Stop `watch` after N seconds [default: 0 = until Ctrl+C]
    --before-ms <MS>    Cutoff timestamp for `purge`
    --out <PATH>        Write `export` output to a file instead of stdout
    --yes               Confirm `delete-data`
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Sample,
    Watch,
    Classify,
    Report,
    Info,
    Export,
    DeleteData,
    Purge,
    Help,
}

#[derive(Debug)]
struct Cli {
    command: Command,
    db_path: Option<PathBuf>,
    limit: u32,
    before_ms: Option<i64>,
    interval_secs: u64,
    duration_secs: u64,
    out_path: Option<PathBuf>,
    yes: bool,
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Cli, String> {
    let mut command = None;
    let mut db_path = None;
    let mut limit = 20;
    let mut before_ms = None;
    let mut interval_secs = 5;
    let mut duration_secs = 0;
    let mut out_path = None;
    let mut yes = false;

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--db" => db_path = Some(PathBuf::from(iter.next().ok_or("--db needs a value")?)),
            "--limit" => {
                limit = iter
                    .next()
                    .ok_or("--limit needs a value")?
                    .parse()
                    .map_err(|_| "--limit must be a positive integer")?;
            }
            "--before-ms" => {
                before_ms = Some(
                    iter.next()
                        .ok_or("--before-ms needs a value")?
                        .parse()
                        .map_err(|_| "--before-ms must be a timestamp in milliseconds")?,
                );
            }
            "--interval" => {
                interval_secs = iter
                    .next()
                    .ok_or("--interval needs a value")?
                    .parse()
                    .map_err(|_| "--interval must be a whole number of seconds")?;
            }
            "--duration" => {
                duration_secs = iter
                    .next()
                    .ok_or("--duration needs a value")?
                    .parse()
                    .map_err(|_| "--duration must be a whole number of seconds")?;
            }
            "--out" => out_path = Some(PathBuf::from(iter.next().ok_or("--out needs a value")?)),
            "--yes" => yes = true,
            "sample" => command = Some(Command::Sample),
            "watch" => command = Some(Command::Watch),
            "classify" => command = Some(Command::Classify),
            "report" => command = Some(Command::Report),
            "info" => command = Some(Command::Info),
            "export" => command = Some(Command::Export),
            "delete-data" => command = Some(Command::DeleteData),
            "purge" => command = Some(Command::Purge),
            "help" | "--help" | "-h" => command = Some(Command::Help),
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    Ok(Cli {
        command: command.unwrap_or(Command::Help),
        db_path,
        limit,
        before_ms,
        interval_secs,
        duration_secs,
        out_path,
        yes,
    })
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_target(false)
        .init();

    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(cli) => cli,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    if cli.command == Command::Help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<(), String> {
    let mut config = Config::default();
    if let Some(db_path) = &cli.db_path {
        config.db_path = db_path.clone();
    }

    let store = Store::open(&config.db_path).map_err(|err| err.to_string())?;

    match cli.command {
        Command::Sample => {
            let mut source = SysinfoSource::new().map_err(|err| err.to_string())?;
            // CPU usage is a delta between two refreshes; give sysinfo its
            // minimum interval so the one-shot CLI reports a real number.
            std::thread::sleep(std::time::Duration::from_millis(250));
            let stored = run_once_with_power(&mut source, &store, power_status())
                .map_err(|err| err.to_string())?;
            print!("{}", render_report(std::slice::from_ref(&stored)));
        }
        Command::Watch => {
            if cli.interval_secs == 0 {
                return Err("--interval must be at least 1 second".to_string());
            }
            let mut source = SysinfoSource::new().map_err(|err| err.to_string())?;
            let interval = std::time::Duration::from_secs(cli.interval_secs);
            let duration = std::time::Duration::from_secs(cli.duration_secs);
            let started = std::time::Instant::now();
            loop {
                let stored = run_once_with_power(&mut source, &store, power_status())
                    .map_err(|err| err.to_string())?;
                print!("{}", render_report(std::slice::from_ref(&stored)));
                if cli.duration_secs > 0 && started.elapsed() >= duration {
                    break;
                }
                std::thread::sleep(interval);
            }
        }
        Command::Classify => {
            let mut source = SysinfoSource::new().map_err(|err| err.to_string())?;
            std::thread::sleep(std::time::Duration::from_millis(250));
            let stored = run_once_with_power(&mut source, &store, power_status())
                .map_err(|err| err.to_string())?;
            print!("{}", render_report(std::slice::from_ref(&stored)));

            let features = WorkloadFeatures::extract(&stored.snapshot);
            let rules = rule_based(&features);
            let classifier = WorkloadClassifier::new(
                WorkloadModel::load_embedded().map_err(|err| err.to_string())?,
            );
            let learned = classifier
                .classify(&features)
                .map_err(|err| err.to_string())?;

            println!(
                "features: cpu={:.2} mem={:.2} procs={:.2} top={:.2} disk={:.2} battery={:.0} thermal={:.2}",
                features.cpu_usage,
                features.memory_pressure,
                features.process_count,
                features.top_process_cpu,
                features.disk_activity,
                features.on_battery,
                features.thermal,
            );
            println!(
                "rules:    {} ({:.0}% confidence) - {}",
                rules.category.as_str(),
                rules.confidence * 100.0,
                rules.explanation
            );
            println!(
                "model:    {} ({:.0}% confidence) - {}",
                learned.category.as_str(),
                learned.confidence * 100.0,
                learned.explanation
            );
        }
        Command::Report => {
            let samples = store
                .recent_samples(cli.limit)
                .map_err(|err| err.to_string())?;
            print!("{}", render_report(&samples));
        }
        Command::Info => print_hardware_info()?,
        Command::Export => {
            let export = store.export_all(cli.limit).map_err(|err| err.to_string())?;
            let json = serde_json::to_string_pretty(&export).map_err(|err| err.to_string())?;
            match &cli.out_path {
                Some(path) => {
                    std::fs::write(path, json).map_err(|err| err.to_string())?;
                    println!("exported to {}", path.display());
                }
                None => println!("{json}"),
            }
        }
        Command::DeleteData => {
            if !cli.yes {
                return Err("delete-data permanently removes local data; re-run with --yes".into());
            }
            store
                .delete_all_user_data()
                .map_err(|err| err.to_string())?;
            println!("deleted all locally stored AISO data");
        }
        Command::Purge => {
            let before_ms = cli
                .before_ms
                .ok_or_else(|| "purge requires --before-ms".to_string())?;
            let report = purge_before(&store, before_ms).map_err(|err| err.to_string())?;
            println!(
                "purged {} telemetry sample(s) and {} activity row(s) before {}",
                report.deleted_samples, report.deleted_activities, before_ms
            );
            tracing::info!(now = now_unix_ms(), "retention cleanup complete");
        }
        Command::Help => unreachable!("help handled before opening the database"),
    }
    Ok(())
}

fn print_hardware_info() -> Result<(), String> {
    let profile = aiso_hardware::detect().map_err(|err| err.to_string())?;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

    println!(
        "CPU:      {} ({} logical, {} physical)",
        profile.cpu_brand,
        profile.logical_cores,
        profile
            .physical_cores
            .map(|cores| cores.to_string())
            .unwrap_or_else(|| "?".to_string())
    );
    println!(
        "Memory:   {:.1} GiB",
        profile.total_memory_bytes as f64 / GIB
    );
    println!(
        "OS:       {} {}",
        profile.os_name.as_deref().unwrap_or("unknown"),
        profile.os_version.as_deref().unwrap_or("")
    );
    println!("Arch:     {}", profile.architecture);
    for disk in &profile.disks {
        let label = if disk.name == disk.mount_point {
            disk.mount_point.clone()
        } else {
            format!("{} at {}", disk.name, disk.mount_point)
        };
        println!(
            "Disk:     {} ({:.1} GiB free of {:.1} GiB{})",
            label,
            disk.available_bytes as f64 / GIB,
            disk.total_bytes as f64 / GIB,
            if disk.is_removable { ", removable" } else { "" }
        );
    }
    match power_status() {
        Some(power) => println!(
            "Power:    {} | battery {} | charging {}",
            match power.on_ac {
                Some(true) => "AC",
                Some(false) => "battery",
                None => "unknown source",
            },
            power
                .battery_percent
                .map(|percent| format!("{percent}%"))
                .unwrap_or_else(|| "n/a".to_string()),
            power
                .charging
                .map(|charging| if charging { "yes" } else { "no" })
                .unwrap_or("unknown"),
        ),
        None => println!("Power:    unavailable on this platform"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, String> {
        parse_args(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn defaults_to_help() {
        assert_eq!(parse(&[]).expect("parse").command, Command::Help);
    }

    #[test]
    fn parses_sample_with_db() {
        let cli = parse(&["sample", "--db", "custom.db"]).expect("parse");
        assert_eq!(cli.command, Command::Sample);
        assert_eq!(cli.db_path, Some(PathBuf::from("custom.db")));
    }

    #[test]
    fn parses_report_limit() {
        let cli = parse(&["report", "--limit", "5"]).expect("parse");
        assert_eq!(cli.command, Command::Report);
        assert_eq!(cli.limit, 5);
    }

    #[test]
    fn parses_purge_cutoff() {
        let cli = parse(&["purge", "--before-ms", "1234"]).expect("parse");
        assert_eq!(cli.command, Command::Purge);
        assert_eq!(cli.before_ms, Some(1234));
    }

    #[test]
    fn parses_watch_options() {
        let cli = parse(&["watch", "--interval", "2", "--duration", "30"]).expect("parse");
        assert_eq!(cli.command, Command::Watch);
        assert_eq!(cli.interval_secs, 2);
        assert_eq!(cli.duration_secs, 30);
    }

    #[test]
    fn parses_info_command() {
        assert_eq!(parse(&["info"]).expect("parse").command, Command::Info);
    }

    #[test]
    fn parses_classify_command() {
        assert_eq!(
            parse(&["classify"]).expect("parse").command,
            Command::Classify
        );
    }

    #[test]
    fn parses_export_options() {
        let cli = parse(&["export", "--out", "memory.json", "--limit", "50"]).expect("parse");
        assert_eq!(cli.command, Command::Export);
        assert_eq!(cli.out_path, Some(PathBuf::from("memory.json")));
        assert_eq!(cli.limit, 50);
    }

    #[test]
    fn parses_delete_data_confirmation() {
        let cli = parse(&["delete-data", "--yes"]).expect("parse");
        assert_eq!(cli.command, Command::DeleteData);
        assert!(cli.yes);
    }

    #[test]
    fn rejects_non_numeric_intervals() {
        assert!(parse(&["watch", "--interval", "fast"]).is_err());
        assert!(parse(&["watch", "--duration", "-5"]).is_err());
    }

    #[test]
    fn rejects_unknown_argument() {
        assert!(parse(&["optimize-everything"]).is_err());
    }

    #[test]
    fn rejects_missing_values() {
        assert!(parse(&["sample", "--db"]).is_err());
        assert!(parse(&["report", "--limit"]).is_err());
        assert!(parse(&["report", "--limit", "many"]).is_err());
    }
}
