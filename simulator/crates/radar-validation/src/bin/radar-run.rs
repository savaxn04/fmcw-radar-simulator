//! Thin CLI: argument handling and output only; all simulation/policy lives in libraries.
use radar_validation::{
    batch::run_batch,
    presets::{approved_suite, built_in_scenario, mvp_suite, MVP_SUITE_ID},
};
use std::{env, fs, process::ExitCode};

const HELP: &str = "radar-run list\nradar-run scenario <id> [--output <path.json>]\nradar-run suite [--output <path.json>] (historical mvp-v1)\nradar-run s7 [--output <path.json>] (approved DD-019)\nradar-run seeds <id> --seeds <u64,u64,...> [--output <path.json>]\n\nSeed lists use decimal u64 values, 1..=64 entries, and require a noisy scenario.\nExit codes: 0 passed; 2 completed report has failures; 1 usage/execution/export error.\nWithout --output, JSON is written to stdout. Existing output files are replaced.";

fn execute(args: &[String]) -> Result<u8, Box<dyn std::error::Error>> {
    if args.is_empty() || args == ["--help"] || args == ["help"] {
        println!("{HELP}");
        return Ok(0);
    }
    if args == ["list"] {
        for s in mvp_suite()? {
            println!("{}", s.id);
        }
        return Ok(0);
    }
    let (batch_id, base, mut cursor) = match args[0].as_str() {
        "suite" => (MVP_SUITE_ID.to_string(), mvp_suite()?, 1),
        "s7" => ("s7-dd019".to_string(), approved_suite()?, 1),
        "scenario" | "seeds" => {
            let id = args.get(1).ok_or("missing scenario identifier")?;
            (id.clone(), vec![built_in_scenario(id)?], 2)
        }
        _ => return Err("unknown command; use --help".into()),
    };
    let mut output = None;
    let mut seeds = None;
    while cursor < args.len() {
        let value = args.get(cursor + 1).ok_or("missing option value")?;
        match args[cursor].as_str() {
            "--output" if output.is_none() => output = Some(value),
            "--seeds" if seeds.is_none() && args[0] == "seeds" => {
                let parsed = value
                    .split(',')
                    .map(str::parse::<u64>)
                    .collect::<Result<Vec<_>, _>>()?;
                if parsed.is_empty() || parsed.len() > 64 {
                    return Err("seed batch must contain 1..=64 entries".into());
                }
                seeds = Some(parsed);
            }
            _ => return Err("unknown, duplicate, or inapplicable option".into()),
        }
        cursor += 2;
    }
    let scenarios = if args[0] == "seeds" {
        seeds
            .ok_or("seeds command requires --seeds")?
            .into_iter()
            .map(|seed| base[0].with_noise_seed(seed))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        base
    };
    let report = run_batch(&batch_id, &scenarios)?;
    let json = report.to_json()?;
    match output {
        Some(path) => fs::write(path, format!("{json}\n"))?,
        None => println!("{json}"),
    }
    eprintln!(
        "{}: {} runs, {} passed, {} failed; TP={} FP={} FN={}",
        report.batch_id,
        report.aggregate.run_count,
        report.aggregate.passed_runs,
        report.aggregate.failed_runs,
        report.aggregate.true_positives,
        report.aggregate.false_positives,
        report.aggregate.false_negatives
    );
    Ok(if report.aggregate.failed_runs == 0 {
        0
    } else {
        2
    })
}

fn main() -> ExitCode {
    match execute(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
