use std::path::PathBuf;

use chetap_factory_core::LocalStore;
use clap::{Parser, Subcommand};
use directories::ProjectDirs;

#[derive(Debug, Parser)]
#[command(name = "chetap-factory", version, about = "Local-first software factory")]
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
    Remove {
        id: String,
    },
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
                        println!("{}\t{}\t{}", project.id, project.name, project.root_path.display());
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
    }

    Ok(())
}
