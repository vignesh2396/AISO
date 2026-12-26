//! AISO command-line entry point.
//!
//! Every command is observe-only or self-scoped: nothing here modifies the
//! operating system. Optimization actions run through the safety controller.

use std::path::PathBuf;
use std::process::ExitCode;

use aiso::pipeline::{purge_before, render_report, run_once_with_power};
use aiso_assistant::{ActionHistoryEntry, Assistant, AssistantContext};
use aiso_automation::{
    AutomationConfig, AutomationEngine, HardwareClass, Observation, SimulatedTarget,
    UserPreferences, persist_decision,
};
use aiso_core::Config;
use aiso_diagnostics::DiagnosticRegistry;
use aiso_discovery::{
    Evidence, PromotionCriteria, StrategyState, StrategyTemplate, ValidationOutcome,
    generate_candidates, load_latest_registry, save_registry,
};
use aiso_memory::{MemoryDomain, Store};
use aiso_optimizer::{AuditEntry, Optimizer, SqliteAudit};
use aiso_policy::{
    ExperimentConfig, NO_ACTION, NoActionPolicy, StaticPolicy, evaluate_policy, run_experiment,
};
use aiso_safety::OperatingMode;
use aiso_telemetry::{SysinfoSource, now_unix_ms};
use aiso_windows_adapter::{active_power_scheme, power_status};
use aiso_workload::{
    WorkloadCategory, WorkloadClassifier, WorkloadFeatures, WorkloadModel, rule_based,
};

const USAGE: &str = "\
AISO - Adaptive Intelligence System Optimizer (development preview)

USAGE:
    aiso [OPTIONS] <COMMAND>

COMMANDS:
    sample              Capture one telemetry sample and store it
    watch               Capture samples in the foreground until stopped
    classify            Sample once and show the workload classification
    optimize            Propose/execute a registered optimization action
    experiment          Compare the learned bandit policy with baselines (simulated)
    automate            Run the adaptive automation loop in simulation
    discover            Generate, evaluate and register candidate strategies (simulated)
    diagnose            Run a catalog-driven read-only diagnostic
    mcp                 Serve read-only local MCP tools over stdio
    ask                 Ask the offline local assistant a question
    report              Show recent telemetry samples
    info                Show hardware inventory and power status
    export              Export memory, telemetry and activity as JSON
    delete-data         Delete all locally stored data (requires --yes)
    purge               Delete samples older than --before-ms
    help                Show this help

OPTIONS:
    --db <PATH>         SQLite database path [default: %LOCALAPPDATA%\\AISO\\aiso.db]
    --config <PATH>     TOML configuration file (invalid files fall back to defaults)
    --limit <N>         Max rows for `report` / `export` [default: 20]
    --interval <SECS>   Sampling interval for `watch` [default: 5]
    --duration <SECS>   Stop `watch` after N seconds [default: 0 = until Ctrl+C]
    --before-ms <MS>    Cutoff timestamp for `purge`
    --out <PATH>        Write `export` output to a file instead of stdout
    --yes               Confirm `delete-data`
    --list              List registered actions or diagnostics
    --action <ID>       Action id for `optimize`
    --param <K=V>       Action or diagnostic parameter (repeatable)
    --mode <MODE>       observe_only | assisted | autonomous_safe [default: observe_only]
    --approve           User approval required by assisted mode
    --authorize-autonomy  Required to run autonomous_safe (low-risk actions without asking)
    --dry-run           Validate and report without applying anything
    --rollback-after    Undo the action right after executing it
    --steps <N>         Training steps per seed for `experiment` [default: 400]
    --eval-steps <N>    Evaluation steps per seed for `experiment` [default: 200]
    --seeds <N>         Independent simulated environments [default: 5]
    --rounds <N>        Automation rounds for `automate` [default: 6]
    --seed <N>          PRNG seed for `automate` [default: 1]
    --candidates <N>    Max candidates evaluated by `discover` [default: 6]
    --query <TEXT>      Question for `ask`
    --diagnostic <ID>   Diagnostic id for `diagnose`
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Sample,
    Watch,
    Classify,
    Optimize,
    Experiment,
    Automate,
    Discover,
    Ask,
    Diagnose,
    Mcp,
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
    action: Option<String>,
    params: Vec<(String, String)>,
    mode: Option<String>,
    approve: bool,
    dry_run: bool,
    rollback_after: bool,
    list: bool,
    train_steps: u32,
    eval_steps: u32,
    seeds: u64,
    rounds: u32,
    seed: u64,
    candidates: u32,
    query: Option<String>,
    diagnostic: Option<String>,
    config_path: Option<PathBuf>,
    authorize_autonomy: bool,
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
    let mut action = None;
    let mut params = Vec::new();
    let mut mode = None;
    let mut approve = false;
    let mut dry_run = false;
    let mut rollback_after = false;
    let mut list = false;
    let mut train_steps = 400;
    let mut eval_steps = 200;
    let mut seeds = 5;
    let mut rounds = 6;
    let mut seed = 1;
    let mut candidates = 6;
    let mut query = None;
    let mut diagnostic = None;
    let mut config_path = None;
    let mut authorize_autonomy = false;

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
            "--action" => action = Some(iter.next().ok_or("--action needs a value")?),
            "--param" => {
                let raw = iter.next().ok_or("--param needs key=value")?;
                let (key, value) = raw
                    .split_once('=')
                    .ok_or_else(|| format!("--param expects key=value, got {raw}"))?;
                params.push((key.to_string(), value.to_string()));
            }
            "--mode" => mode = Some(iter.next().ok_or("--mode needs a value")?),
            "--approve" => approve = true,
            "--dry-run" => dry_run = true,
            "--rollback-after" => rollback_after = true,
            "--list" => list = true,
            "--steps" => {
                train_steps = iter
                    .next()
                    .ok_or("--steps needs a value")?
                    .parse()
                    .map_err(|_| "--steps must be a positive integer")?;
            }
            "--eval-steps" => {
                eval_steps = iter
                    .next()
                    .ok_or("--eval-steps needs a value")?
                    .parse()
                    .map_err(|_| "--eval-steps must be a positive integer")?;
            }
            "--seeds" => {
                seeds = iter
                    .next()
                    .ok_or("--seeds needs a value")?
                    .parse()
                    .map_err(|_| "--seeds must be a positive integer")?;
            }
            "--rounds" => {
                rounds = iter
                    .next()
                    .ok_or("--rounds needs a value")?
                    .parse()
                    .map_err(|_| "--rounds must be a positive integer")?;
            }
            "--seed" => {
                seed = iter
                    .next()
                    .ok_or("--seed needs a value")?
                    .parse()
                    .map_err(|_| "--seed must be a positive integer")?;
            }
            "--candidates" => {
                candidates = iter
                    .next()
                    .ok_or("--candidates needs a value")?
                    .parse()
                    .map_err(|_| "--candidates must be a positive integer")?;
            }
            "--query" => query = Some(iter.next().ok_or("--query needs a value")?),
            "--diagnostic" => diagnostic = Some(iter.next().ok_or("--diagnostic needs a value")?),
            "--config" => {
                config_path = Some(PathBuf::from(iter.next().ok_or("--config needs a value")?))
            }
            "--authorize-autonomy" => authorize_autonomy = true,
            "sample" => command = Some(Command::Sample),
            "watch" => command = Some(Command::Watch),
            "classify" => command = Some(Command::Classify),
            "optimize" => command = Some(Command::Optimize),
            "experiment" => command = Some(Command::Experiment),
            "automate" => command = Some(Command::Automate),
            "discover" => command = Some(Command::Discover),
            "ask" => command = Some(Command::Ask),
            "diagnose" => command = Some(Command::Diagnose),
            "mcp" => command = Some(Command::Mcp),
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
        action,
        params,
        mode,
        approve,
        dry_run,
        rollback_after,
        list,
        train_steps,
        eval_steps,
        seeds,
        rounds,
        seed,
        candidates,
        query,
        diagnostic,
        config_path,
        authorize_autonomy,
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
    let mut config = match &cli.config_path {
        Some(path) => {
            let (config, warning) = Config::load_or_default(path);
            if let Some(warning) = warning {
                eprintln!("warning: {warning}");
            }
            config
        }
        None => Config::default(),
    };
    if let Some(db_path) = &cli.db_path {
        config.db_path = db_path.clone();
    }

    if cli.command == Command::Diagnose {
        return run_diagnose_command(cli);
    }
    if cli.command == Command::Mcp {
        return aiso::mcp::serve_stdio_with_db(cli.db_path.as_deref());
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
        Command::Optimize => run_optimize(cli, &store)?,
        Command::Experiment => run_experiment_command(cli)?,
        Command::Automate => run_automation_command(cli, &store)?,
        Command::Discover => run_discover_command(cli, &store)?,
        Command::Ask => run_ask_command(cli, &store)?,
        Command::Diagnose => unreachable!("diagnose is handled before opening the database"),
        Command::Mcp => unreachable!("mcp is handled before opening the database"),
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

fn run_diagnose_command(cli: &Cli) -> Result<(), String> {
    let registry = DiagnosticRegistry::builtin().map_err(|error| error.to_string())?;

    if cli.list {
        for descriptor in registry.descriptors() {
            println!(
                "{:<24} category={:<10?} input={:<10} timeout={}ms - {}",
                descriptor.id,
                descriptor.category,
                descriptor.primary_input,
                descriptor.timeout_ms,
                descriptor.description
            );
        }
        return Ok(());
    }

    let diagnostic_id = cli
        .diagnostic
        .as_deref()
        .ok_or_else(|| "diagnose requires --diagnostic <id> (or --list)".to_string())?;
    let options = params_to_json(&cli.params);
    let result = registry
        .run(diagnostic_id, &options)
        .map_err(|error| error.to_string())?;

    println!("diagnostic: {}", result.diagnostic_id);
    println!("status:     {:?}", result.status);
    println!("summary:    {}", result.summary);
    println!("observed:   {}", result.observed_at_ms);
    println!("duration:   {}ms", result.duration_ms);
    println!(
        "details:\n{}",
        serde_json::to_string_pretty(&result.details).map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_ask_command(cli: &Cli, store: &Store) -> Result<(), String> {
    let query = cli
        .query
        .as_deref()
        .ok_or_else(|| "ask requires --query \"<question>\"".to_string())?;

    let hardware = aiso_hardware::detect().ok();
    let recent_samples = store.recent_samples(20).map_err(|err| err.to_string())?;
    let recent_activity = store.recent_activity(20).map_err(|err| err.to_string())?;
    let recent_actions = store
        .recall(MemoryDomain::Experience, 100)
        .map_err(|err| err.to_string())?
        .into_iter()
        .filter_map(|record| {
            let content = record.content;
            Some(ActionHistoryEntry {
                action_id: content.get("action_id")?.as_str()?.to_string(),
                status: content.get("status")?.as_str()?.to_string(),
                recorded_at_ms: content.get("recorded_at_ms")?.as_i64()?,
                summary: content
                    .get("summary")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect();
    let paused = store
        .latest(MemoryDomain::Preference, "monitoring_paused")
        .map_err(|err| err.to_string())?
        .map(|entry| entry.content == serde_json::json!(true))
        .unwrap_or(false);

    let context = AssistantContext {
        hardware,
        recent_samples,
        recent_actions,
        recent_activity,
        paused,
    };
    let response = Assistant::ask(query, &context);

    println!("{}", response.answer);
    if !response.evidence.is_empty() {
        println!("\nevidence:");
        for line in &response.evidence {
            println!("  - {line}");
        }
    }
    if !response.suggestions.is_empty() {
        println!("\ntry:");
        for line in &response.suggestions {
            println!("  - {line}");
        }
    }
    Ok(())
}

fn default_templates() -> Vec<StrategyTemplate> {
    vec![
        StrategyTemplate::new(
            "sampling-interval",
            "self.sampling_interval",
            "seconds",
            vec![
                serde_json::json!(5),
                serde_json::json!(10),
                serde_json::json!(30),
                serde_json::json!(60),
            ],
        ),
        StrategyTemplate::new(
            "defer-analysis",
            "self.defer_analysis",
            "minutes",
            vec![
                serde_json::json!(5),
                serde_json::json!(15),
                serde_json::json!(30),
            ],
        ),
        StrategyTemplate::new(
            "power-plan",
            "power.plan.switch",
            "plan",
            vec![
                serde_json::json!("balanced"),
                serde_json::json!("high performance"),
                serde_json::json!("power saver"),
            ],
        ),
    ]
}

fn run_discover_command(cli: &Cli, store: &Store) -> Result<(), String> {
    if cli.candidates == 0 {
        return Err("--candidates must be at least 1".to_string());
    }

    let mut registry = load_latest_registry(store)
        .map_err(|err| err.to_string())?
        .unwrap_or_default();
    let templates = default_templates();
    let approved = approved_actions();
    let candidates =
        generate_candidates(&templates, &approved, 2).map_err(|err| err.to_string())?;

    let config = ExperimentConfig {
        seeds: 3,
        train_steps: 100,
        eval_steps: 100,
        noise: 0.1,
        tolerance: 0.02,
    };
    let baseline = evaluate_policy(|| NoActionPolicy, &approved, &config);
    let criteria = PromotionCriteria::default();

    println!(
        "discovery: {} template(s) -> {} candidate(s); evaluating up to {} (SIMULATED)",
        templates.len(),
        candidates.len(),
        cli.candidates
    );
    println!(
        "baseline no_action mean reward: {:.4}",
        baseline.mean_reward
    );

    for candidate in candidates.iter().take(cli.candidates as usize) {
        if let Some(record) = registry.record(&candidate.id) {
            println!(
                "  {:<28} already registered ({})",
                candidate.id,
                record.state.as_str()
            );
            continue;
        }

        registry
            .register(candidate.clone(), now_unix_ms())
            .map_err(|err| err.to_string())?;
        let evaluation = evaluate_policy(
            || StaticPolicy::new(candidate.action_id.clone()),
            &approved,
            &config,
        );
        registry
            .record_evidence(
                &candidate.id,
                Evidence {
                    experiment_id: format!("sim-static-{}", candidate.id),
                    mean_reward: evaluation.mean_reward,
                    std_dev: evaluation.std_dev,
                    seeds: evaluation.seeds,
                    steps: evaluation.steps,
                    recorded_at_ms: now_unix_ms(),
                },
                now_unix_ms(),
            )
            .map_err(|err| err.to_string())?;
        let outcome = registry
            .validate(
                &candidate.id,
                &criteria,
                baseline.mean_reward,
                now_unix_ms(),
            )
            .map_err(|err| err.to_string())?;
        let verdict = match outcome {
            ValidationOutcome::Validated => "validated".to_string(),
            ValidationOutcome::NotValidated(reasons) => reasons.join("; "),
        };
        println!(
            "  {:<28} {:>9.4}  {}",
            candidate.id, evaluation.mean_reward, verdict
        );
    }

    println!();
    println!("ranking (best evidence first):");
    for record in registry.ranked() {
        let score = record
            .best_evidence()
            .map(|evidence| format!("{:.4}", evidence.mean_reward))
            .unwrap_or_else(|| "n/a".to_string());
        println!(
            "  {:<28} {:<11} {}",
            record.candidate.id,
            record.state.as_str(),
            score
        );
    }
    match registry.active() {
        Some(record) => println!("active:  {}", record.candidate.id),
        None => println!("active:  none"),
    }

    if cli.approve {
        let best_validated = registry
            .ranked()
            .into_iter()
            .find(|record| record.state == StrategyState::Validated)
            .map(|record| record.candidate.id.clone());
        match best_validated {
            Some(id) => {
                registry
                    .promote(&id, true, now_unix_ms())
                    .map_err(|err| err.to_string())?;
                println!("promoted: {id} (user approved)");
            }
            None => println!("nothing promoted: no validated candidate"),
        }
    }

    save_registry(store, &registry).map_err(|err| err.to_string())?;
    println!(
        "registry saved to the Second Brain ({} transition(s) of history)",
        registry.history().len()
    );
    Ok(())
}

fn run_automation_command(cli: &Cli, store: &Store) -> Result<(), String> {
    if cli.rounds == 0 {
        return Err("--rounds must be at least 1".to_string());
    }

    let profile = aiso_hardware::detect().map_err(|err| err.to_string())?;
    let power = power_status();
    let base = Observation {
        hardware: HardwareClass::from_specs(profile.total_memory_bytes, profile.logical_cores),
        workload: WorkloadCategory::Mixed,
        battery_percent: power.and_then(|status| status.battery_percent),
        on_battery: power
            .and_then(|status| status.on_ac)
            .map(|on_ac| !on_ac)
            .unwrap_or(false),
        thermal_celsius: None,
    };

    let workloads = [
        WorkloadCategory::Gaming,
        WorkloadCategory::Idle,
        WorkloadCategory::Development,
        WorkloadCategory::Browsing,
        WorkloadCategory::Mixed,
        WorkloadCategory::Background,
    ];

    let mut target = SimulatedTarget::new(base, [0.1, 0.25, 0.2], 0.02, cli.seed);
    let mut engine = AutomationEngine::new(AutomationConfig::default(), UserPreferences::default());

    println!(
        "automation simulation: hardware={} seed={} rounds={}",
        base.hardware.as_str(),
        cli.seed,
        cli.rounds
    );
    for round in 0..cli.rounds {
        target.set_observation(Observation {
            workload: workloads[round as usize % workloads.len()],
            ..base
        });
        let decision = engine
            .step(&mut target, i64::from(round) * 61_000)
            .map_err(|err| err.to_string())?;
        persist_decision(store, &decision).map_err(|err| err.to_string())?;
        println!(
            "t={:>7}ms {:<16?} {} -> {} | reward {:?} | {}",
            decision.at_ms,
            decision.action,
            decision.previous_profile.as_str(),
            decision.profile.as_str(),
            decision.reward_after.or(decision.reward_before),
            decision.reasons.join("; ")
        );
    }
    println!("decision history stored in the Second Brain (SIMULATED target)");
    Ok(())
}

fn approved_actions() -> Vec<String> {
    let mut actions = vec![NO_ACTION.to_string()];
    actions.extend(
        aiso::app_registry()
            .descriptors()
            .into_iter()
            .filter(|descriptor| {
                descriptor
                    .capabilities
                    .iter()
                    .all(|capability| capability.is_allowed())
            })
            .map(|descriptor| descriptor.id.clone()),
    );
    actions
}

fn run_experiment_command(cli: &Cli) -> Result<(), String> {
    if cli.train_steps == 0 || cli.eval_steps == 0 || cli.seeds == 0 {
        return Err("--steps, --eval-steps and --seeds must be at least 1".to_string());
    }
    let actions = approved_actions();
    let config = ExperimentConfig {
        seeds: cli.seeds,
        train_steps: cli.train_steps,
        eval_steps: cli.eval_steps,
        noise: 0.1,
        tolerance: 0.02,
    };
    let report = run_experiment(&actions, &config).map_err(|err| err.to_string())?;

    println!("experiment: SIMULATED environment, not real hardware measurements");
    println!("actions:    {}", actions.join(", "));
    println!(
        "config:     {} seeds x {} train / {} eval steps",
        config.seeds, config.train_steps, config.eval_steps
    );
    println!();
    println!("{:<16} {:>12} {:>10}", "policy", "mean reward", "std dev");
    for result in &report.results {
        println!(
            "{:<16} {:>12.4} {:>10.4}",
            result.policy, result.evaluation.mean_reward, result.evaluation.std_dev
        );
    }
    println!();
    println!("verdict:    {}", report.verdict.summary());
    Ok(())
}

fn run_optimize(cli: &Cli, store: &Store) -> Result<(), String> {
    let mode = OperatingMode::from_label(cli.mode.as_deref().unwrap_or("observe_only"))
        .ok_or_else(|| {
            "unknown --mode; use observe_only, assisted or autonomous_safe".to_string()
        })?;
    if mode == OperatingMode::AutonomousSafe && !cli.authorize_autonomy {
        return Err(
            "autonomous_safe applies low-risk actions without asking; re-run with --authorize-autonomy"
                .to_string(),
        );
    }

    if cli.list {
        for descriptor in aiso::app_registry().descriptors() {
            println!(
                "{:<24} risk={:<6?} reversible={:<5} simulated={:<5} - {}",
                descriptor.id,
                descriptor.risk,
                descriptor.reversible,
                descriptor.simulated,
                descriptor.description
            );
        }
        return Ok(());
    }

    let action_id = cli
        .action
        .as_deref()
        .ok_or_else(|| "optimize requires --action <id> (or --list)".to_string())?;
    let params = params_to_json(&cli.params);
    let audit = SqliteAudit::new(store);
    let mut optimizer = Optimizer::new(aiso::app_registry(), mode, &audit)
        .with_autonomy_authorized(mode == OperatingMode::AutonomousSafe);

    println!("mode:     {}", mode.as_str());
    println!("action:   {action_id}");
    println!("params:   {params}");

    let proposal = optimizer
        .propose(action_id, &params, cli.approve, cli.dry_run)
        .map_err(|err| err.to_string())?;
    println!("safety:   {}", proposal.decision.summary());

    let report = optimizer
        .execute(&proposal, cli.dry_run)
        .map_err(|err| err.to_string())?;
    print_audit(report.audit_id, &report.entry);

    if cli.rollback_after && report.outcome.is_some() {
        let rollback = optimizer.rollback(&report).map_err(|err| err.to_string())?;
        print_audit(rollback.audit_id, &rollback.entry);
    }
    Ok(())
}

fn params_to_json(pairs: &[(String, String)]) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (key, raw) in pairs {
        let value = if let Ok(number) = raw.parse::<u64>() {
            serde_json::Value::from(number)
        } else if let Ok(boolean) = raw.parse::<bool>() {
            serde_json::Value::from(boolean)
        } else {
            serde_json::Value::from(raw.clone())
        };
        map.insert(key.clone(), value);
    }
    serde_json::Value::Object(map)
}

fn print_audit(audit_id: i64, entry: &AuditEntry) {
    println!(
        "audit #{audit_id}: status={:?} simulated={} dry_run={}",
        entry.status, entry.simulated, entry.dry_run
    );
    println!("  summary: {}", entry.summary);
    if let Some(before) = &entry.before {
        println!("  before:  {before}");
    }
    if let Some(after) = &entry.after {
        println!("  after:   {after}");
    }
    if let Some(error) = &entry.error {
        println!("  error:   {error}");
    }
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
    if let Some(scheme) = active_power_scheme() {
        println!(
            "Scheme:   {} ({})",
            scheme.name.as_deref().unwrap_or("custom"),
            scheme.guid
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
    fn parses_optimize_flags() {
        let cli = parse(&[
            "optimize",
            "--action",
            "self.sampling_interval",
            "--param",
            "seconds=10",
            "--param",
            "plan=balanced",
            "--mode",
            "assisted",
            "--approve",
            "--dry-run",
            "--rollback-after",
        ])
        .expect("parse");

        assert_eq!(cli.command, Command::Optimize);
        assert_eq!(cli.action.as_deref(), Some("self.sampling_interval"));
        assert_eq!(
            cli.params,
            vec![
                ("seconds".to_string(), "10".to_string()),
                ("plan".to_string(), "balanced".to_string())
            ]
        );
        assert_eq!(cli.mode.as_deref(), Some("assisted"));
        assert!(cli.approve && cli.dry_run && cli.rollback_after);
    }

    #[test]
    fn parses_optimize_list() {
        let cli = parse(&["optimize", "--list"]).expect("parse");
        assert!(cli.list);
    }

    #[test]
    fn rejects_malformed_param() {
        assert!(parse(&["optimize", "--param", "seconds"]).is_err());
    }

    #[test]
    fn params_convert_to_typed_json() {
        let json = params_to_json(&[
            ("seconds".to_string(), "10".to_string()),
            ("enabled".to_string(), "true".to_string()),
            ("plan".to_string(), "balanced".to_string()),
        ]);
        assert_eq!(
            json,
            serde_json::json!({ "seconds": 10, "enabled": true, "plan": "balanced" })
        );
    }

    #[test]
    fn parses_experiment_options() {
        let cli = parse(&[
            "experiment",
            "--steps",
            "100",
            "--eval-steps",
            "50",
            "--seeds",
            "2",
        ])
        .expect("parse");
        assert_eq!(cli.command, Command::Experiment);
        assert_eq!((cli.train_steps, cli.eval_steps, cli.seeds), (100, 50, 2));
    }

    #[test]
    fn parses_automation_options() {
        let cli = parse(&["automate", "--rounds", "3", "--seed", "7"]).expect("parse");
        assert_eq!(cli.command, Command::Automate);
        assert_eq!(cli.rounds, 3);
        assert_eq!(cli.seed, 7);
    }

    #[test]
    fn parses_autonomy_authorization() {
        let cli = parse(&[
            "optimize",
            "--mode",
            "autonomous_safe",
            "--authorize-autonomy",
        ])
        .expect("parse");
        assert!(cli.authorize_autonomy);
        assert_eq!(cli.mode.as_deref(), Some("autonomous_safe"));
    }

    #[test]
    fn parses_config_path() {
        let cli = parse(&["report", "--config", "aiso.toml"]).expect("parse");
        assert_eq!(cli.config_path, Some(PathBuf::from("aiso.toml")));
    }

    #[test]
    fn parses_ask_query() {
        let cli = parse(&["ask", "--query", "why is my laptop slow"]).expect("parse");
        assert_eq!(cli.command, Command::Ask);
        assert_eq!(cli.query.as_deref(), Some("why is my laptop slow"));
    }

    #[test]
    fn parses_discovery_options() {
        let cli = parse(&["discover", "--candidates", "3", "--approve"]).expect("parse");
        assert_eq!(cli.command, Command::Discover);
        assert_eq!(cli.candidates, 3);
        assert!(cli.approve);
    }

    #[test]
    fn parses_diagnostic_options() {
        let cli = parse(&["diagnose", "--diagnostic", "system.health"]).expect("parse");
        assert_eq!(cli.command, Command::Diagnose);
        assert_eq!(cli.diagnostic.as_deref(), Some("system.health"));
    }

    #[test]
    fn parses_mcp_command() {
        assert_eq!(parse(&["mcp"]).expect("parse").command, Command::Mcp);
    }

    #[test]
    fn approved_actions_start_with_no_action() {
        let actions = approved_actions();
        assert_eq!(actions.first().map(String::as_str), Some(NO_ACTION));
        assert!(actions.len() > 1, "registry actions must be included");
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
