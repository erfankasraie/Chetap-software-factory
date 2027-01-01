use std::{fs, path::PathBuf};

use chetap_factory_core::LocalStore;
use chetap_factory_executor::{ExecutionProfile, LocalExecutor};
use chetap_factory_manifest::{MANIFEST_PATH, MAX_MANIFEST_BYTES, Manifest};
use clap::{Parser, Subcommand, ValueEnum};
use directories::ProjectDirs;

#[derive(Debug, Parser)]
#[command(
    name = "chetap-factory",
    version,
    about = "Local-first software factory"
)]
struct Cli {
    /// Override the Factory data directory.
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Manage local Git projects.
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Plan or locally execute a Manifest build/test profile.
    Run {
        /// ID printed by 'chetap-factory project list'.
        project_id: String,
        /// Stable component key from .chetap/factory.yaml.
        #[arg(long)]
        component: String,
        /// Manifest profile to plan or execute.
        #[arg(long, value_enum, default_value_t = CliProfile::Quick)]
        profile: CliProfile,
        /// Execute the plan. Without this flag the command is dry-run only.
        #[arg(long)]
        execute: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
#[value(rename_all = "kebab-case")]
enum CliProfile {
    Build,
    Quick,
    Full,
    Lint,
    Integration,
}

impl From<CliProfile> for ExecutionProfile {
    fn from(profile: CliProfile) -> Self {
        match profile {
            CliProfile::Build => Self::Build,
            CliProfile::Quick => Self::Quick,
            CliProfile::Full => Self::Full,
            CliProfile::Lint => Self::Lint,
            CliProfile::Integration => Self::Integration,
        }
    }
}

#[derive(Debug, Subcommand)]
enum ProjectCommand {
    /// Register an existing local Git working tree.
    Add {
        path: PathBuf,
        /// Optional display name. Defaults to the directory name.
        #[arg(long)]
        name: Option<String>,
    },
    /// List registered projects.
    List,
    /// Remove a project from the Factory registry without deleting its files.
    Remove { id: String },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let data_dir = match cli.data_dir {
        Some(path) => path,
        None => ProjectDirs::from("ir", "Chetap", "SoftwareFactory")
            .ok_or("could not resolve the operating-system data directory")?
            .data_local_dir()
            .to_path_buf(),
    };
    let database_path = data_dir.join("factory.sqlite3");
    let mut store = LocalStore::open(database_path)?;

    match cli.command {
        Command::Project { command } => match command {
            ProjectCommand::Add { path, name } => {
                let project = store.register_project(path, name.as_deref())?;
                println!("Registered {} ({})", project.name, project.id);
                println!("{}", project.root_path.display());
            }
            ProjectCommand::List => {
                let projects = store.list_projects()?;
                if projects.is_empty() {
                    println!("No projects registered.");
                } else {
                    for project in projects {
                        println!(
                            "{}\t{}\t{}",
                            project.id,
                            project.name,
                            project.root_path.display()
                        );
                    }
                }
            }
            ProjectCommand::Remove { id } => {
                if store.unregister_project(&id)? {
                    println!("Project registration removed. Project files were not changed.");
                } else {
                    println!("No registered project found with id {id}.");
                }
            }
        },
        Command::Run {
            project_id,
            component,
            profile,
            execute,
        } => {
            let project = store
                .list_projects()?
                .into_iter()
                .find(|project| project.id == project_id)
                .ok_or_else(|| format!("no registered project found with id '{project_id}'"))?;
            let workspace_root = project.root_path.canonicalize()?;
            let manifest_path = fs::canonicalize(workspace_root.join(MANIFEST_PATH))?;
            if !manifest_path.starts_with(&workspace_root) || !manifest_path.is_file() {
                return Err(
                    "Manifest path must be a regular file inside the registered workspace.".into(),
                );
            }
            let manifest_size = fs::metadata(&manifest_path)?.len();
            if manifest_size > MAX_MANIFEST_BYTES as u64 {
                return Err(format!(
                    "Manifest is too large ({manifest_size} bytes; maximum {MAX_MANIFEST_BYTES})."
                )
                .into());
            }
            let manifest_source = fs::read_to_string(&manifest_path)?;
            let manifest = Manifest::parse_yaml(&manifest_source)?;
            let profile = ExecutionProfile::from(profile);
            let executor = LocalExecutor::default();
            let plan = executor.plan(&manifest, &workspace_root, &component, profile)?;

            println!("Local execution plan");
            println!("Project: {}", project.name);
            println!(
                "Component: {} ({})",
                plan.component_name(),
                plan.component_key()
            );
            println!("Profile: {}", plan.profile().as_str());
            println!("Manifest: {}", plan.manifest_digest());
            for step in plan.steps() {
                let arguments = step
                    .arguments()
                    .iter()
                    .map(|argument| argument.to_string_lossy().into_owned())
                    .collect::<Vec<_>>();
                println!(
                    "  {} [{:?}] {} {:?} ({}s, cwd: {})",
                    step.id(),
                    step.tool(),
                    step.program(),
                    arguments,
                    step.timeout_seconds(),
                    step.working_directory().display()
                );
            }

            if !execute {
                println!(
                    "Plan only; no process was started. Re-run with --execute to approve execution."
                );
                return Ok(());
            }

            let report = executor.execute(&plan, true)?;
            for step in &report.steps {
                println!(
                    "[{}] {} ({} ms, exit: {})",
                    step.outcome.as_str(),
                    step.id,
                    step.elapsed_ms,
                    step.exit_code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "unknown".to_owned())
                );
                if !step.stdout.is_empty() {
                    print!("{}", step.stdout);
                    if !step.stdout.ends_with('\n') {
                        println!();
                    }
                }
                if !step.stderr.is_empty() {
                    eprint!("{}", step.stderr);
                    if !step.stderr.ends_with('\n') {
                        eprintln!();
                    }
                }
                if step.stdout_truncated || step.stderr_truncated {
                    println!("Output was truncated by the local capture limit.");
                }
            }
            if !report.successful {
                return Err("local execution did not complete successfully".into());
            }
        }
    }

    Ok(())
}
