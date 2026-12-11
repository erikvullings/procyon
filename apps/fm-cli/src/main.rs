//! Command line host for the file manager engine.
//!
//! Used for diagnostics and for generating the benchmark fixtures described in
//! task 0065. Like the Axum host it is a thin adapter over `fm-application`.

mod agent;
mod agent_stats;
mod fixture;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "fm-cli")]
#[command(about = "File manager CLI for diagnostics and fixture generation")]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run one agent turn in a folder and print the answer
    ///
    /// Read-only unless --allow-edits is given. Steps go to stderr, the answer to stdout; the
    /// exit code is non-zero when the turn does not end with an answer. The model is the app's
    /// chat role, a saved --profile used as it is, or an --endpoint named for this run; none of
    /// them changes the app's settings.
    Agent(Box<agent::AgentCommand>),

    /// Rank the agent's tools by how often their calls fail, are repaired or repeated
    ///
    /// Counts of the last 30 days, kept per tool and model on this device: names and outcome
    /// categories only, never arguments or results.
    AgentStats {
        /// Print the report as JSON instead of text
        #[arg(long)]
        json: bool,

        /// Show only the first N tools
        #[arg(long, default_value_t = 15)]
        top: usize,

        /// Where the app keeps its settings (default: the app's own directory)
        #[arg(long)]
        config_dir: Option<PathBuf>,
    },

    /// Generate performance benchmark fixtures
    Fixture {
        #[command(subcommand)]
        command: FixtureCommand,
    },
}

#[derive(Subcommand)]
enum FixtureCommand {
    /// Generate a flat directory with specified number of entries
    FlatDirectory {
        /// Number of entries (1000, 10000, 100000, or 1000000)
        #[arg(value_parser = ["1000", "10000", "100000", "1000000"])]
        count: String,

        /// Target directory (created if missing)
        #[arg(short, long)]
        target: Option<PathBuf>,
    },

    /// Generate 10,000 small files for copy testing
    SmallFiles {
        /// Target directory (created if missing)
        #[arg(short, long)]
        target: Option<PathBuf>,
    },

    /// Generate a multi-gigabyte sparse file
    LargeFile {
        /// Size in GiB (default: 1)
        #[arg(short, long, default_value = "1")]
        size_gib: u64,

        /// Target directory (created if missing)
        #[arg(short, long)]
        target: Option<PathBuf>,
    },

    /// Generate deeply nested directory structure
    DeeplyNested {
        /// Nesting depth (default: 100)
        #[arg(short, long, default_value = "100")]
        depth: usize,

        /// Target directory (created if missing)
        #[arg(short, long)]
        target: Option<PathBuf>,
    },

    /// Generate directories with long Unicode names
    UnicodeNames {
        /// Number of entries (default: 100)
        #[arg(short, long, default_value = "100")]
        count: usize,

        /// Target directory (created if missing)
        #[arg(short, long)]
        target: Option<PathBuf>,
    },

    /// Generate all fixtures (convenience command)
    All {
        /// Target base directory (created if missing)
        #[arg(short, long)]
        target: Option<PathBuf>,
    },
}

fn main() -> Result<std::process::ExitCode> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Agent(command) => {
            let json = command.json;
            let runtime = tokio::runtime::Runtime::new()?;
            let outcome = runtime.block_on(agent::run(&command, &mut |step| {
                if !json {
                    eprintln!("• {step}");
                }
            }));
            let outcome = match outcome {
                Ok(outcome) => outcome,
                Err(error) => agent::AgentOutcome {
                    error: Some(format!("{error:#}")),
                    ..agent::AgentOutcome::default()
                },
            };
            if json {
                println!("{}", serde_json::to_string(&outcome)?);
            } else if let Some(answer) = &outcome.answer {
                println!("{answer}");
            } else if let Some(error) = &outcome.error {
                eprintln!("error: {error}");
            }
            if let (false, Some(error)) = (json, &outcome.recording_error) {
                eprintln!("warning: the recording was not written: {error}");
            }
            return Ok(if outcome.ok {
                std::process::ExitCode::SUCCESS
            } else {
                std::process::ExitCode::FAILURE
            });
        }
        Commands::AgentStats {
            json,
            top,
            config_dir,
        } => {
            let report = agent_stats::stats(config_dir.as_deref());
            if json {
                println!("{}", serde_json::to_string(&report)?);
            } else {
                print!("{}", agent_stats::render(&report, top));
            }
            return Ok(std::process::ExitCode::SUCCESS);
        }
        Commands::Fixture { command } => match command {
            FixtureCommand::FlatDirectory { count, target } => {
                let count: usize = count.parse()?;
                let base = target.unwrap_or_else(|| "fixtures/benchmark".into());
                fixture::flat_directory(&base, count)?;
                println!("Generated {} flat entries in {}", count, base.display());
            }
            FixtureCommand::SmallFiles { target } => {
                let base = target.unwrap_or_else(|| "fixtures/benchmark/small-files".into());
                fixture::small_files(&base, 10_000)?;
                println!("Generated 10,000 small files in {}", base.display());
            }
            FixtureCommand::LargeFile { size_gib, target } => {
                let base = target.unwrap_or_else(|| "fixtures/benchmark".into());
                fixture::large_sparse_file(&base, size_gib)?;
                println!(
                    "Generated sparse file ({}GiB) in {}",
                    size_gib,
                    base.display()
                );
            }
            FixtureCommand::DeeplyNested { depth, target } => {
                let base = target.unwrap_or_else(|| "fixtures/benchmark/nested".into());
                fixture::deeply_nested(&base, depth)?;
                println!(
                    "Generated deeply nested structure ({} levels) in {}",
                    depth,
                    base.display()
                );
            }
            FixtureCommand::UnicodeNames { count, target } => {
                let base = target.unwrap_or_else(|| "fixtures/benchmark/unicode".into());
                fixture::unicode_names(&base, count)?;
                println!(
                    "Generated {} unicode-named entries in {}",
                    count,
                    base.display()
                );
            }
            FixtureCommand::All { target } => {
                let base = target.unwrap_or_else(|| "fixtures/benchmark".into());
                println!("Generating all fixtures in {}...", base.display());

                fixture::flat_directory(&base, 1_000)?;
                println!("  ✓ 1,000 flat entries");

                fixture::flat_directory(&base, 10_000)?;
                println!("  ✓ 10,000 flat entries");

                fixture::flat_directory(&base, 100_000)?;
                println!("  ✓ 100,000 flat entries");

                let small_files_dir = base.join("small-files");
                fixture::small_files(&small_files_dir, 10_000)?;
                println!("  ✓ 10,000 small files");

                fixture::large_sparse_file(&base, 1)?;
                println!("  ✓ 1 GiB sparse file");

                let nested_dir = base.join("nested");
                fixture::deeply_nested(&nested_dir, 100)?;
                println!("  ✓ Deeply nested structure (100 levels)");

                let unicode_dir = base.join("unicode");
                fixture::unicode_names(&unicode_dir, 100)?;
                println!("  ✓ 100 unicode-named entries");

                println!("\nAll fixtures generated successfully!");
            }
        },
    }

    Ok(std::process::ExitCode::SUCCESS)
}
