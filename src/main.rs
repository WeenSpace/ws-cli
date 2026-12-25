use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, ExitStatus};

const CONFIG_SCHEMA_VERSION: u32 = 1;
const DEFAULT_MAX_MEMORY_MIB: u64 = 1024;
const WORKSPACE_MANIFEST: &str = "ws.toml";

#[derive(Parser)]
#[command(
    name = "ws",
    version,
    about = "Manage worker modules and preflight requirements"
)]
struct Cli {
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,
    #[arg(long, global = true, value_name = "MIB", default_value_t = DEFAULT_MAX_MEMORY_MIB)]
    max_memory_mib: u64,
    #[arg(
        long,
        global = true,
        value_name = "DIR",
        help = "Workspace root containing ws.toml"
    )]
    workspace: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        help = "Override the configured Compose file"
    )]
    compose_file: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        help = "Override the configured Skaffold file"
    )]
    skaffold_file: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show CLI usage, commands, options, and help paths.
    Info,
    /// Build or start configured monorepo projects.
    Workspace {
        #[command(subcommand)]
        command: WorkspaceCommand,
    },
    /// Manage local infrastructure or run the Skaffold pipeline.
    Infra {
        #[command(subcommand)]
        command: InfraCommand,
    },
    #[command(about = "Inspect and configure worker modules")]
    Module {
        /// Inspect and configure worker modules.
        #[command(subcommand)]
        command: ModuleCommand,
    },
}

#[derive(Subcommand)]
enum WorkspaceCommand {
    /// List configured workspace targets and projects.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Build a project target locally or build all Skaffold artifacts.
    Build {
        target: Option<String>,
        #[arg(long, value_enum, default_value_t = WorkspaceRunner::Local)]
        runner: WorkspaceRunner,
        #[arg(long)]
        project: Option<String>,
    },
    /// Start a local project or run the Skaffold development pipeline.
    Start {
        target: Option<String>,
        #[arg(long, value_enum, default_value_t = WorkspaceRunner::Local)]
        runner: WorkspaceRunner,
        #[arg(long)]
        project: Option<String>,
        #[arg(long, value_name = "CONTEXT")]
        kube_context: Option<String>,
    },
}

#[derive(Subcommand)]
enum InfraCommand {
    /// Show configured Compose, Skaffold, chart, and service paths.
    Info,
    /// Start Compose services or run the Skaffold development pipeline.
    Start {
        #[arg(long, value_enum, default_value_t = InfraRunner::Compose)]
        runner: InfraRunner,
        #[arg(long = "profile", value_name = "PROFILE")]
        profiles: Vec<String>,
        #[arg(long = "service", value_name = "SERVICE")]
        services: Vec<String>,
        #[arg(long, value_name = "CONTEXT")]
        kube_context: Option<String>,
    },
    /// Stop selected Compose services or delete the Skaffold deployment.
    Stop {
        #[arg(long, value_enum, default_value_t = InfraRunner::Compose)]
        runner: InfraRunner,
        #[arg(long = "profile", value_name = "PROFILE")]
        profiles: Vec<String>,
        #[arg(long = "service", value_name = "SERVICE")]
        services: Vec<String>,
        #[arg(long, value_name = "CONTEXT")]
        kube_context: Option<String>,
        #[arg(long, requires = "kube_context")]
        confirm_delete: bool,
    },
    /// Show Compose services or Kubernetes pod status.
    Status {
        #[arg(long, value_enum, default_value_t = InfraRunner::Compose)]
        runner: InfraRunner,
        #[arg(long = "profile", value_name = "PROFILE")]
        profiles: Vec<String>,
        #[arg(long, value_name = "CONTEXT")]
        kube_context: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
enum WorkspaceRunner {
    #[default]
    Local,
    Skaffold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
enum InfraRunner {
    #[default]
    Compose,
    Skaffold,
}

#[derive(Subcommand)]
enum ModuleCommand {
    /// List registered modules and their runtime profiles.
    List {
        #[arg(long)]
        enabled_only: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show metadata and requirements for a module.
    Info { name: String },
    /// Enable a module after checking its prerequisites.
    Enable { name: String },
    /// Disable a module.
    Disable {
        name: String,
        #[arg(long)]
        force: bool,
    },
    /// Check module, tool, and schema prerequisites.
    Deps {
        name: String,
        #[arg(long)]
        tree: bool,
    },
    /// Set a module memory estimate and concurrency cap.
    Tune {
        name: String,
        #[arg(long, value_name = "MIB")]
        memory_mib: u64,
        #[arg(long, value_name = "COUNT")]
        concurrency: u32,
    },
    /// Validate enabled modules and the global memory budget.
    Validate {
        #[arg(long)]
        strict: bool,
    },
}

#[derive(Clone, Copy)]
struct BuiltinModule {
    name: &'static str,
    version: &'static str,
    description: &'static str,
    required_tools: &'static [&'static str],
    dependencies: &'static [&'static str],
    schemas: &'static [&'static str],
    default_memory_mib: u64,
    default_concurrency: u32,
    downstream: &'static [&'static str],
}

const MODULES: &[BuiltinModule] = &[
    BuiltinModule {
        name: "asset-discovery",
        version: "0.1.0",
        description: "Asset inventory discovery module metadata and preflight requirements.",
        required_tools: &["nmap", "katana", "playwright"],
        dependencies: &[],
        schemas: &[
            "postgres: asset_inventory schema",
            "redis: ws:asset-discovery:* keyspace",
        ],
        default_memory_mib: 256,
        default_concurrency: 1,
        downstream: &["risk-finding"],
    },
    BuiltinModule {
        name: "risk-finding",
        version: "0.1.0",
        description: "Risk finding module metadata and pipeline dependency declarations.",
        required_tools: &[],
        dependencies: &["asset-discovery"],
        schemas: &[
            "postgres: risk_findings schema",
            "redis: ws:risk-finding:* keyspace",
        ],
        default_memory_mib: 256,
        default_concurrency: 1,
        downstream: &["risk-prioritization"],
    },
    BuiltinModule {
        name: "risk-prioritization",
        version: "0.1.0",
        description: "Risk prioritization module metadata and pipeline dependency declarations.",
        required_tools: &[],
        dependencies: &["risk-finding"],
        schemas: &["postgres: risk_prioritization schema"],
        default_memory_mib: 128,
        default_concurrency: 1,
        downstream: &[],
    },
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    schema_version: u32,
    modules: BTreeMap<String, ModuleState>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            modules: MODULES
                .iter()
                .map(|module| {
                    (
                        module.name.to_owned(),
                        ModuleState {
                            enabled: false,
                            memory_mib: module.default_memory_mib,
                            concurrency: module.default_concurrency,
                            ..ModuleState::default()
                        },
                    )
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct ModuleState {
    enabled: bool,
    memory_mib: u64,
    concurrency: u32,
    default_memory_mib: Option<u64>,
    version: Option<String>,
    description: Option<String>,
    required_tools: Vec<String>,
    dependencies: Vec<String>,
    schemas: Vec<String>,
}

impl Default for ModuleState {
    fn default() -> Self {
        Self {
            enabled: false,
            memory_mib: 128,
            concurrency: 1,
            default_memory_mib: None,
            version: None,
            description: None,
            required_tools: Vec::new(),
            dependencies: Vec::new(),
            schemas: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct WorkspaceManifest {
    workspace: WorkspaceSettings,
    infra: InfraSettings,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct WorkspaceSettings {
    targets: BTreeMap<String, Vec<WorkspaceProject>>,
}

#[derive(Clone, Debug, Deserialize)]
struct WorkspaceProject {
    name: String,
    path: PathBuf,
    #[serde(default)]
    build: Vec<String>,
    #[serde(default)]
    start: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct InfraSettings {
    compose_file: PathBuf,
    skaffold_file: PathBuf,
    chart_directory: PathBuf,
    default_profiles: Vec<String>,
    compose_profiles: BTreeMap<String, Vec<String>>,
}

struct WorkspaceStore {
    root: PathBuf,
    manifest: WorkspaceManifest,
    compose_file: PathBuf,
    skaffold_file: PathBuf,
}

impl WorkspaceStore {
    fn load(
        root: Option<PathBuf>,
        compose_override: Option<PathBuf>,
        skaffold_override: Option<PathBuf>,
    ) -> Result<Self> {
        let root = root.unwrap_or(env::current_dir().context("failed to get current directory")?);
        let root = root
            .canonicalize()
            .with_context(|| format!("workspace root {} does not exist", root.display()))?;
        let manifest_path = root.join(WORKSPACE_MANIFEST);
        let contents = fs::read_to_string(&manifest_path).with_context(|| {
            format!(
                "failed to read workspace manifest {}; create it or pass --workspace",
                manifest_path.display()
            )
        })?;
        let manifest: WorkspaceManifest = toml::from_str(&contents)
            .with_context(|| format!("failed to parse {}", manifest_path.display()))?;
        let compose_file = resolve_workspace_path(
            &root,
            compose_override.unwrap_or_else(|| manifest.infra.compose_file.clone()),
            "infra.compose_file",
        )?;
        let skaffold_file = resolve_workspace_path(
            &root,
            skaffold_override.unwrap_or_else(|| manifest.infra.skaffold_file.clone()),
            "infra.skaffold_file",
        )?;
        Ok(Self {
            root,
            manifest,
            compose_file,
            skaffold_file,
        })
    }

    fn project_path(&self, project: &WorkspaceProject) -> Result<PathBuf> {
        let path = resolve_workspace_path(&self.root, project.path.clone(), "project.path")?;
        if !path.is_dir() {
            bail!(
                "project '{}' path is not a directory: {}",
                project.name,
                path.display()
            );
        }
        Ok(path)
    }

    fn chart_directory(&self) -> Result<PathBuf> {
        resolve_workspace_path(
            &self.root,
            self.manifest.infra.chart_directory.clone(),
            "infra.chart_directory",
        )
    }
}

fn resolve_workspace_path(root: &Path, path: PathBuf, field: &str) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        bail!("workspace manifest must set {field}");
    }
    let path = if path.is_absolute() {
        path
    } else {
        root.join(path)
    };
    path.canonicalize()
        .with_context(|| format!("{field} path does not exist: {}", path.display()))
}

struct ConfigStore {
    path: PathBuf,
    config: Config,
}

impl ConfigStore {
    fn load(path: Option<PathBuf>) -> Result<Self> {
        let path = path.unwrap_or_else(default_config_path);
        let mut config = if path.exists() {
            let contents = fs::read_to_string(&path)
                .with_context(|| format!("failed to read config {}", path.display()))?;
            toml::from_str::<Config>(&contents)
                .with_context(|| format!("failed to parse config {}", path.display()))?
        } else {
            Config::default()
        };
        if config.schema_version != CONFIG_SCHEMA_VERSION {
            bail!(
                "unsupported config schema version {}; expected {}",
                config.schema_version,
                CONFIG_SCHEMA_VERSION
            );
        }
        for module in MODULES {
            config
                .modules
                .entry(module.name.to_owned())
                .or_insert_with(|| ModuleState {
                    enabled: false,
                    memory_mib: module.default_memory_mib,
                    concurrency: module.default_concurrency,
                    ..ModuleState::default()
                });
        }
        Ok(Self { path, config })
    }

    fn save(&self) -> Result<()> {
        let parent = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create config directory {}", parent.display()))?;
        let contents =
            toml::to_string_pretty(&self.config).context("failed to serialize config")?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent).with_context(|| {
            format!(
                "failed to create a temporary config in {}",
                parent.display()
            )
        })?;
        temporary
            .write_all(contents.as_bytes())
            .context("failed to write temporary config")?;
        temporary
            .persist(&self.path)
            .with_context(|| format!("failed to replace config {}", self.path.display()))?;
        Ok(())
    }

    fn state(&self, name: &str) -> Result<&ModuleState> {
        self.config
            .modules
            .get(name)
            .with_context(|| format!("unknown module '{name}'"))
    }

    fn state_mut(&mut self, name: &str) -> Result<&mut ModuleState> {
        self.config
            .modules
            .get_mut(name)
            .with_context(|| format!("unknown module '{name}'"))
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Info => print_cli_info()?,
        Command::Workspace { command } => {
            let store = WorkspaceStore::load(cli.workspace, cli.compose_file, cli.skaffold_file)?;
            run_workspace(&store, command)?;
        }
        Command::Infra { command } => {
            let store = WorkspaceStore::load(cli.workspace, cli.compose_file, cli.skaffold_file)?;
            run_infra(&store, command)?;
        }
        Command::Module { command } => {
            let mut store = ConfigStore::load(cli.config)?;
            run_module(&mut store, command, cli.max_memory_mib)?;
        }
    }
    Ok(())
}

fn run_module(store: &mut ConfigStore, command: ModuleCommand, max_memory_mib: u64) -> Result<()> {
    match command {
        ModuleCommand::List { enabled_only, json } => {
            list_modules(&store.config, enabled_only, json)?;
        }
        ModuleCommand::Info { name } => info(store, &name)?,
        ModuleCommand::Enable { name } => {
            validate_enable(store, &name, max_memory_mib)?;
            store.state_mut(&name)?.enabled = true;
            ensure_total_budget(&store.config, max_memory_mib)?;
            store.save()?;
            println!("Enabled module '{name}'.");
        }
        ModuleCommand::Disable { name, force } => disable(store, &name, force)?,
        ModuleCommand::Deps { name, tree } => deps(store, &name, tree)?,
        ModuleCommand::Tune {
            name,
            memory_mib,
            concurrency,
        } => {
            if memory_mib == 0 || concurrency == 0 {
                bail!("memory-mib and concurrency must both be greater than zero");
            }
            let per_module = memory_mib
                .checked_mul(u64::from(concurrency))
                .context("module memory budget overflow")?;
            if per_module > max_memory_mib {
                bail!(
                    "module '{name}' budget {per_module} MiB exceeds --max-memory-mib {max_memory_mib}"
                );
            }
            {
                let state = store.state_mut(&name)?;
                state.memory_mib = memory_mib;
                state.concurrency = concurrency;
            }
            ensure_total_budget(&store.config, max_memory_mib)?;
            store.save()?;
            println!("Tuned '{name}': {memory_mib} MiB per worker, concurrency {concurrency}.");
        }
        ModuleCommand::Validate { strict } => validate(store, max_memory_mib, strict)?,
    }
    Ok(())
}

fn print_cli_info() -> Result<()> {
    let mut root = Cli::command();
    let mut root_help = Vec::new();
    root.write_help(&mut root_help)
        .context("failed to generate CLI help")?;
    println!(
        "ws {}\n\nTo see help text, you can run:\n\n  ws help\n  ws <command> help\n  ws <command> <subcommand> --help\n",
        env!("CARGO_PKG_VERSION")
    );
    print!(
        "{}",
        String::from_utf8(root_help).context("CLI help was not UTF-8")?
    );

    for (name, title) in [
        ("workspace", "Workspace commands"),
        ("infra", "Infrastructure commands"),
        ("module", "Module commands"),
    ] {
        if let Some(subcommand) = root.find_subcommand_mut(name) {
            subcommand.set_bin_name(format!("ws {name}"));
            let mut help = Vec::new();
            subcommand
                .write_help(&mut help)
                .with_context(|| format!("failed to generate {name} help"))?;
            println!(
                "\n{title}:\n{}",
                String::from_utf8(help).context("command help was not UTF-8")?
            );
        }
    }
    Ok(())
}

fn run_workspace(store: &WorkspaceStore, command: WorkspaceCommand) -> Result<()> {
    match command {
        WorkspaceCommand::List { json } => list_workspace(store, json),
        WorkspaceCommand::Build {
            target,
            runner: WorkspaceRunner::Skaffold,
            project,
        } => {
            if target.is_some() || project.is_some() {
                bail!("Skaffold builds all configured image artifacts; omit target and --project");
            }
            run_process(
                "skaffold",
                &[
                    "build".to_owned(),
                    "--filename".to_owned(),
                    store.skaffold_file.to_string_lossy().into_owned(),
                ],
                &store.root,
            )
        }
        WorkspaceCommand::Build {
            target,
            runner: WorkspaceRunner::Local,
            project,
        } => {
            let target = target
                .context("local builds require a target; choose one from `ws workspace list`")?;
            if target == "all" {
                if project.is_some() {
                    bail!("--project cannot be used with the 'all' target");
                }
                for name in store.manifest.workspace.targets.keys() {
                    build_target(store, name, None)?;
                }
                Ok(())
            } else {
                build_target(store, &target, project.as_deref())
            }
        }
        WorkspaceCommand::Start {
            target,
            runner: WorkspaceRunner::Skaffold,
            project,
            kube_context,
        } => {
            if target.is_some() || project.is_some() {
                bail!(
                    "Skaffold starts the configured workspace pipeline; omit target and --project"
                );
            }
            let context = required_context(kube_context)?;
            run_process(
                "skaffold",
                &[
                    "dev".to_owned(),
                    "--filename".to_owned(),
                    store.skaffold_file.to_string_lossy().into_owned(),
                    "--kube-context".to_owned(),
                    context,
                ],
                &store.root,
            )
        }
        WorkspaceCommand::Start {
            target,
            runner: WorkspaceRunner::Local,
            project,
            kube_context,
        } => {
            if kube_context.is_some() {
                bail!("--kube-context is only valid with --runner skaffold");
            }
            let target = target
                .context("local start requires a target; choose one from `ws workspace list`")?;
            start_target(store, &target, project.as_deref())
        }
    }
}

fn list_workspace(store: &WorkspaceStore, json: bool) -> Result<()> {
    let targets = store
        .manifest
        .workspace
        .targets
        .iter()
        .flat_map(|(target, projects)| {
            projects.iter().map(move |project| {
                serde_json::json!({
                    "target": target,
                    "project": project.name,
                    "path": project.path,
                    "build_configured": !project.build.is_empty(),
                    "start_configured": !project.start.is_empty(),
                })
            })
        })
        .collect::<Vec<_>>();
    if json {
        println!("{}", serde_json::to_string_pretty(&targets)?);
    } else {
        println!(
            "{:<14} {:<24} {:<9} {:<8} PATH",
            "TARGET", "PROJECT", "BUILD", "START"
        );
        for item in targets {
            println!(
                "{:<14} {:<24} {:<9} {:<8} {}",
                item["target"].as_str().unwrap_or_default(),
                item["project"].as_str().unwrap_or_default(),
                if item["build_configured"].as_bool().unwrap_or(false) {
                    "yes"
                } else {
                    "no"
                },
                if item["start_configured"].as_bool().unwrap_or(false) {
                    "yes"
                } else {
                    "no"
                },
                item["path"].as_str().unwrap_or_default()
            );
        }
    }
    Ok(())
}

fn build_target(store: &WorkspaceStore, target: &str, project_name: Option<&str>) -> Result<()> {
    let projects = target_projects(store, target)?;
    let selected = select_projects(projects, project_name)?;
    for project in selected {
        if project.build.is_empty() {
            bail!("project '{}' has no build command in ws.toml", project.name);
        }
        let cwd = store.project_path(project)?;
        run_process(&project.build[0], &project.build[1..], &cwd)
            .with_context(|| format!("build failed for {target}/{}", project.name))?;
    }
    Ok(())
}

fn start_target(store: &WorkspaceStore, target: &str, project_name: Option<&str>) -> Result<()> {
    let projects = target_projects(store, target)?;
    let startable = projects
        .iter()
        .filter(|project| !project.start.is_empty())
        .collect::<Vec<_>>();
    let selected = match project_name {
        Some(name) => {
            let project = startable
                .into_iter()
                .find(|project| project.name == name)
                .with_context(|| {
                    format!("no start command for project '{name}' in target '{target}'")
                })?;
            vec![project]
        }
        None if startable.len() == 1 => startable,
        None if startable.is_empty() => {
            bail!("target '{target}' has no local start command configured in ws.toml")
        }
        None => {
            bail!(
                "target '{target}' has multiple startable projects; specify --project (<{}>)",
                startable
                    .iter()
                    .map(|project| project.name.as_str())
                    .collect::<Vec<_>>()
                    .join("|")
            )
        }
    };
    for project in selected {
        let cwd = store.project_path(project)?;
        run_process(&project.start[0], &project.start[1..], &cwd)
            .with_context(|| format!("start failed for {target}/{}", project.name))?;
    }
    Ok(())
}

fn target_projects<'a>(store: &'a WorkspaceStore, target: &str) -> Result<&'a [WorkspaceProject]> {
    store
        .manifest
        .workspace
        .targets
        .get(target)
        .map(Vec::as_slice)
        .with_context(|| {
            format!(
                "unknown workspace target '{target}'; available targets: {}",
                display_list(
                    &store
                        .manifest
                        .workspace
                        .targets
                        .keys()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                )
            )
        })
}

fn select_projects<'a>(
    projects: &'a [WorkspaceProject],
    project_name: Option<&str>,
) -> Result<Vec<&'a WorkspaceProject>> {
    match project_name {
        Some(name) => projects
            .iter()
            .find(|project| project.name == name)
            .map(|project| vec![project])
            .with_context(|| {
                format!(
                    "unknown project '{name}'; available projects: {}",
                    display_list(
                        &projects
                            .iter()
                            .map(|project| project.name.as_str())
                            .collect::<Vec<_>>()
                    )
                )
            }),
        None => Ok(projects.iter().collect()),
    }
}

fn run_infra(store: &WorkspaceStore, command: InfraCommand) -> Result<()> {
    match command {
        InfraCommand::Info => {
            println!("Workspace: {}", store.root.display());
            println!("Compose file: {}", store.compose_file.display());
            println!("Skaffold file: {}", store.skaffold_file.display());
            println!("Charts directory: {}", store.chart_directory()?.display());
            println!(
                "Compose profiles: {}",
                display_list(
                    &store
                        .manifest
                        .infra
                        .compose_profiles
                        .keys()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                )
            );
            for (profile, services) in &store.manifest.infra.compose_profiles {
                println!("  {profile}: {}", display_list(services));
            }
            Ok(())
        }
        InfraCommand::Start {
            runner: InfraRunner::Compose,
            profiles,
            services,
            kube_context,
        } => {
            if kube_context.is_some() {
                bail!("--kube-context is only valid with --runner skaffold");
            }
            let profiles = selected_profiles(store, profiles)?;
            validate_services(store, &profiles, &services)?;
            let mut args = compose_args(store, &profiles);
            args.extend(["up".to_owned(), "-d".to_owned()]);
            args.extend(services);
            run_process("docker", &args, &store.root)
        }
        InfraCommand::Start {
            runner: InfraRunner::Skaffold,
            profiles,
            services,
            kube_context,
        } => {
            ensure_skaffold_args_empty(&profiles, &services)?;
            run_process(
                "skaffold",
                &[
                    "dev".to_owned(),
                    "--filename".to_owned(),
                    store.skaffold_file.to_string_lossy().into_owned(),
                    "--kube-context".to_owned(),
                    required_context(kube_context)?,
                ],
                &store.root,
            )
        }
        InfraCommand::Stop {
            runner: InfraRunner::Compose,
            profiles,
            services,
            kube_context,
            confirm_delete,
        } => {
            if kube_context.is_some() || confirm_delete {
                bail!("--kube-context and --confirm-delete are only valid with --runner skaffold");
            }
            let profiles = selected_profiles(store, profiles)?;
            let services = if services.is_empty() {
                services_for_profiles(store, &profiles)
            } else {
                validate_services(store, &profiles, &services)?;
                services
            };
            if services.is_empty() {
                bail!("no services configured for the selected Compose profiles");
            }
            let mut args = compose_args(store, &profiles);
            args.push("stop".to_owned());
            args.extend(services);
            run_process("docker", &args, &store.root)
        }
        InfraCommand::Stop {
            runner: InfraRunner::Skaffold,
            profiles,
            services,
            kube_context,
            confirm_delete,
        } => {
            ensure_skaffold_args_empty(&profiles, &services)?;
            if !confirm_delete {
                bail!("Skaffold stop deletes resources; pass --confirm-delete and --kube-context");
            }
            run_process(
                "skaffold",
                &[
                    "delete".to_owned(),
                    "--filename".to_owned(),
                    store.skaffold_file.to_string_lossy().into_owned(),
                    "--kube-context".to_owned(),
                    required_context(kube_context)?,
                ],
                &store.root,
            )
        }
        InfraCommand::Status {
            runner: InfraRunner::Compose,
            profiles,
            kube_context,
        } => {
            if kube_context.is_some() {
                bail!("--kube-context is only valid with --runner skaffold");
            }
            let profiles = selected_profiles(store, profiles)?;
            let mut args = compose_args(store, &profiles);
            args.push("ps".to_owned());
            run_process("docker", &args, &store.root)
        }
        InfraCommand::Status {
            runner: InfraRunner::Skaffold,
            profiles,
            kube_context,
        } => {
            if !profiles.is_empty() {
                bail!("--profile is only valid with --runner compose");
            }
            run_process(
                "kubectl",
                &[
                    "--context".to_owned(),
                    required_context(kube_context)?,
                    "get".to_owned(),
                    "pods".to_owned(),
                    "--all-namespaces".to_owned(),
                ],
                &store.root,
            )
        }
    }
}

fn selected_profiles(store: &WorkspaceStore, requested: Vec<String>) -> Result<Vec<String>> {
    let profiles = if requested.is_empty() {
        store.manifest.infra.default_profiles.clone()
    } else {
        requested
    };
    if profiles.is_empty() {
        bail!("no Compose profiles selected; configure infra.default_profiles or pass --profile");
    }
    for profile in &profiles {
        if !store.manifest.infra.compose_profiles.contains_key(profile) {
            bail!("unknown Compose profile '{profile}'");
        }
    }
    Ok(profiles)
}

fn validate_services(
    store: &WorkspaceStore,
    profiles: &[String],
    requested: &[String],
) -> Result<()> {
    for service in requested {
        let available_profiles = store
            .manifest
            .infra
            .compose_profiles
            .iter()
            .filter(|(_, services)| services.contains(service))
            .map(|(profile, _)| profile.as_str())
            .collect::<Vec<_>>();
        if available_profiles.is_empty() {
            bail!("unknown Compose service '{service}'");
        }
        if !available_profiles
            .iter()
            .any(|profile| profiles.iter().any(|selected| selected == profile))
        {
            bail!(
                "service '{service}' is not in the selected profiles; available profiles: {}",
                display_list(&available_profiles)
            );
        }
    }
    Ok(())
}

fn services_for_profiles(store: &WorkspaceStore, profiles: &[String]) -> Vec<String> {
    let services = profiles
        .iter()
        .filter_map(|profile| store.manifest.infra.compose_profiles.get(profile))
        .flatten()
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut services = services.iter().cloned().collect::<Vec<_>>();
    services.sort();
    services
}

fn compose_args(store: &WorkspaceStore, profiles: &[String]) -> Vec<String> {
    let mut args = vec![
        "compose".to_owned(),
        "--file".to_owned(),
        store.compose_file.to_string_lossy().into_owned(),
    ];
    for profile in profiles {
        args.push("--profile".to_owned());
        args.push(profile.clone());
    }
    args
}

fn ensure_skaffold_args_empty(profiles: &[String], services: &[String]) -> Result<()> {
    if !profiles.is_empty() || !services.is_empty() {
        bail!("--profile and --service are only valid with --runner compose");
    }
    Ok(())
}

fn required_context(context: Option<String>) -> Result<String> {
    context
        .filter(|context| !context.trim().is_empty())
        .context("Skaffold/Kubernetes operations require an explicit --kube-context")
}

fn run_process(program: &str, args: &[String], cwd: &Path) -> Result<()> {
    println!(
        "> {} (in {})",
        std::iter::once(program)
            .chain(args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        cwd.display()
    );
    let status: ExitStatus = ProcessCommand::new(program)
        .args(args)
        .current_dir(cwd)
        .status()
        .with_context(|| format!("failed to start '{program}' from {}", cwd.display()))?;
    if !status.success() {
        bail!("'{program}' exited with status {status}");
    }
    Ok(())
}

fn list_modules(config: &Config, enabled_only: bool, json: bool) -> Result<()> {
    let mut modules = Vec::new();
    for (name, state) in &config.modules {
        if enabled_only && !state.enabled {
            continue;
        }
        let builtin = builtin(name);
        modules.push(serde_json::json!({
            "name": name,
            "version": builtin.map_or_else(|| state.version.as_deref().unwrap_or("unknown"), |item| item.version),
            "origin": if builtin.is_some() { "built-in" } else { "plugin" },
            "enabled": state.enabled,
            "default_memory_mib": builtin.map_or_else(
                || state.default_memory_mib.unwrap_or(128),
                |item| item.default_memory_mib
            ),
            "memory_mib": state.memory_mib,
            "concurrency": state.concurrency,
        }));
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&modules)?);
    } else {
        println!(
            "{:<24} {:<9} {:<8} {:>11} {:>10} {:>11}",
            "MODULE", "VERSION", "STATE", "DEFAULT MiB", "MEMORY MiB", "CONCURRENCY"
        );
        for module in modules {
            println!(
                "{:<24} {:<9} {:<8} {:>11} {:>10} {:>11}",
                module["name"].as_str().unwrap_or_default(),
                module["version"].as_str().unwrap_or_default(),
                if module["enabled"].as_bool().unwrap_or(false) {
                    "enabled"
                } else {
                    "disabled"
                },
                module["default_memory_mib"].as_u64().unwrap_or_default(),
                module["memory_mib"].as_u64().unwrap_or_default(),
                module["concurrency"].as_u64().unwrap_or_default()
            );
        }
    }
    Ok(())
}

fn info(store: &ConfigStore, name: &str) -> Result<()> {
    let state = store.state(name)?;
    let module = builtin(name);
    println!("Name: {name}");
    println!(
        "Origin: {}",
        if module.is_some() {
            "built-in"
        } else {
            "plugin"
        }
    );
    println!(
        "Version: {}",
        module.map_or_else(
            || state.version.as_deref().unwrap_or("unknown"),
            |item| item.version
        )
    );
    println!(
        "State: {}",
        if state.enabled { "enabled" } else { "disabled" }
    );
    println!(
        "Memory profile: {} MiB x {}",
        state.memory_mib, state.concurrency
    );
    if let Some(module) = module {
        println!("Default memory: {} MiB", module.default_memory_mib);
        println!("Description: {}", module.description);
        println!("Required tools: {}", display_list(module.required_tools));
        println!("Dependencies: {}", display_list(module.dependencies));
        println!("Schemas: {}", display_list(module.schemas));
        println!("Downstream: {}", display_list(module.downstream));
    } else {
        println!(
            "Default memory: {} MiB",
            state.default_memory_mib.unwrap_or(128)
        );
        println!(
            "Description: {}",
            state
                .description
                .as_deref()
                .unwrap_or("No plugin metadata configured.")
        );
        println!("Required tools: {}", display_list(&state.required_tools));
        println!("Dependencies: {}", display_list(&state.dependencies));
        println!("Schemas: {}", display_list(&state.schemas));
        println!("Downstream: not declared");
    }
    Ok(())
}

fn validate_enable(store: &ConfigStore, name: &str, max_memory_mib: u64) -> Result<()> {
    let state = store.state(name)?;
    let (tools, dependencies) = dependency_closure(&store.config, name, state)?;
    for dependency in dependencies {
        if !store.state(&dependency)?.enabled {
            bail!("cannot enable '{name}': prerequisite module '{dependency}' is disabled");
        }
    }
    for tool in tools {
        if !tool_available(&tool) {
            bail!("cannot enable '{name}': required executable '{tool}' was not found on PATH");
        }
    }
    let budget = state
        .memory_mib
        .checked_mul(u64::from(state.concurrency))
        .context("module memory budget overflow")?;
    if budget > max_memory_mib {
        bail!(
            "cannot enable '{name}': its budget {budget} MiB exceeds --max-memory-mib {max_memory_mib}"
        );
    }
    Ok(())
}

fn disable(store: &mut ConfigStore, name: &str, force: bool) -> Result<()> {
    store.state(name)?;
    let downstream = downstream_enabled(&store.config, name)?;
    if !downstream.is_empty() {
        if force {
            eprintln!(
                "warning: disabling '{name}' while downstream modules remain enabled: {}",
                downstream.join(", ")
            );
        } else {
            bail!(
                "cannot disable '{name}': enabled downstream modules depend on it: {}; pass --force to override",
                downstream.join(", ")
            );
        }
    }
    store.state_mut(name)?.enabled = false;
    store.save()?;
    println!("Disabled module '{name}'.");
    Ok(())
}

fn deps(store: &ConfigStore, name: &str, tree: bool) -> Result<()> {
    let state = store.state(name)?;
    let (tools, dependencies) = dependency_closure(&store.config, name, state)?;
    if tree {
        println!("{name}");
        for schema in schemas(name, state) {
            println!("  schema: {schema}");
        }
        for dependency in direct_dependencies(name, state) {
            print_dependency_tree(&store.config, &dependency, "  ", &mut BTreeSet::new())?;
        }
        for tool in &requirements(name, state).0 {
            println!("  external: {tool} ({})", availability(tool));
        }
    } else {
        println!("Module: {name}");
        println!("Prerequisites: {}", display_list(&dependencies));
        println!("External tools: {}", display_list(&tools));
        println!("External tool status:");
        for tool in &tools {
            println!("  {tool}: {}", availability(tool));
        }
        let mut required_schemas = schemas(name, state).into_iter().collect::<BTreeSet<_>>();
        for dependency in &dependencies {
            required_schemas.extend(schemas(dependency, store.state(dependency)?));
        }
        println!(
            "Schemas: {}",
            display_list(&required_schemas.into_iter().collect::<Vec<_>>())
        );
    }
    for dependency in &dependencies {
        if !store.state(dependency)?.enabled {
            bail!("required module '{dependency}' is disabled");
        }
    }
    for tool in tools {
        if !tool_available(&tool) {
            bail!("required executable '{tool}' was not found on PATH");
        }
    }
    Ok(())
}

fn dependency_closure(
    config: &Config,
    name: &str,
    state: &ModuleState,
) -> Result<(Vec<String>, Vec<String>)> {
    let (root_tools, root_dependencies) = requirements(name, state);
    let mut tools = root_tools.into_iter().collect::<BTreeSet<_>>();
    let mut dependencies = BTreeSet::new();
    let mut pending = root_dependencies;
    while let Some(dependency) = pending.pop() {
        if dependency == name || !dependencies.insert(dependency.clone()) {
            continue;
        }
        let state = config
            .modules
            .get(&dependency)
            .with_context(|| format!("module '{dependency}' is not configured"))?;
        let (required_tools, prerequisites) = requirements(&dependency, state);
        tools.extend(required_tools);
        pending.extend(prerequisites);
    }
    Ok((
        tools.into_iter().collect(),
        dependencies.into_iter().collect(),
    ))
}

fn direct_dependencies(name: &str, state: &ModuleState) -> Vec<String> {
    requirements(name, state).1
}

fn print_dependency_tree(
    config: &Config,
    name: &str,
    indent: &str,
    visited: &mut BTreeSet<String>,
) -> Result<()> {
    let state = config
        .modules
        .get(name)
        .with_context(|| format!("module '{name}' is not configured"))?;
    if !visited.insert(name.to_owned()) {
        println!("{indent}{name} (dependency cycle)");
        return Ok(());
    }
    println!(
        "{indent}{name} ({})",
        if state.enabled { "enabled" } else { "disabled" }
    );
    for schema in schemas(name, state) {
        println!("{indent}  schema: {schema}");
    }
    let (tools, dependencies) = requirements(name, state);
    for dependency in dependencies {
        print_dependency_tree(config, &dependency, &format!("{indent}  "), visited)?;
    }
    for tool in tools {
        println!("{indent}  external: {tool} ({})", availability(&tool));
    }
    Ok(())
}

fn validate(store: &ConfigStore, max_memory_mib: u64, strict: bool) -> Result<()> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    for (name, state) in &store.config.modules {
        if !state.enabled {
            continue;
        }
        let (tools, dependencies) = requirements(name, state);
        for dependency in &dependencies {
            match store.config.modules.get(dependency) {
                Some(prerequisite) if prerequisite.enabled => {}
                Some(_) => errors.push(format!(
                    "enabled module '{name}' requires disabled module '{dependency}'"
                )),
                None => errors.push(format!(
                    "module '{name}' requires unregistered module '{dependency}'"
                )),
            }
        }
        for tool in tools {
            if !tool_available(&tool) {
                warnings.push(format!(
                    "module '{name}' requires executable '{tool}' which is not on PATH"
                ));
            }
        }
        if state.memory_mib == 0 || state.concurrency == 0 {
            errors.push(format!(
                "module '{name}' must have positive memory and concurrency values"
            ));
        }
    }
    if let Err(error) = ensure_total_budget(&store.config, max_memory_mib) {
        errors.push(error.to_string());
    }
    if strict {
        errors.extend(warnings);
        warnings = Vec::new();
    }
    for warning in warnings {
        println!("warning: {warning}");
    }
    for error in &errors {
        eprintln!("error: {error}");
    }
    if !errors.is_empty() {
        bail!("module validation failed with {} error(s)", errors.len());
    }
    println!("Module configuration is valid.");
    Ok(())
}

fn ensure_total_budget(config: &Config, max_memory_mib: u64) -> Result<()> {
    let total = config
        .modules
        .values()
        .filter(|state| state.enabled)
        .try_fold(0_u64, |total, state| {
            let module_budget = state
                .memory_mib
                .checked_mul(u64::from(state.concurrency))
                .context("module memory budget overflow")?;
            total
                .checked_add(module_budget)
                .context("total memory budget overflow")
        })?;
    if total > max_memory_mib {
        bail!(
            "enabled module budgets total {total} MiB, exceeding --max-memory-mib {max_memory_mib}"
        );
    }
    Ok(())
}

fn requirements(name: &str, state: &ModuleState) -> (Vec<String>, Vec<String>) {
    if let Some(module) = builtin(name) {
        let tools = module
            .required_tools
            .iter()
            .map(|tool| (*tool).to_owned())
            .collect();
        let dependencies = module
            .dependencies
            .iter()
            .map(|dependency| (*dependency).to_owned())
            .collect();
        (tools, dependencies)
    } else {
        (state.required_tools.clone(), state.dependencies.clone())
    }
}

fn schemas(name: &str, state: &ModuleState) -> Vec<String> {
    builtin(name).map_or_else(
        || state.schemas.clone(),
        |module| {
            module
                .schemas
                .iter()
                .map(|schema| (*schema).to_owned())
                .collect()
        },
    )
}

fn downstream_enabled(config: &Config, name: &str) -> Result<Vec<String>> {
    let mut downstream = Vec::new();
    for (candidate, state) in &config.modules {
        if !state.enabled {
            continue;
        }
        let (_, dependencies) = dependency_closure(config, candidate, state)?;
        if dependencies.iter().any(|dependency| dependency == name) {
            downstream.push(candidate.clone());
        }
    }
    Ok(downstream)
}

fn builtin(name: &str) -> Option<&'static BuiltinModule> {
    MODULES.iter().find(|module| module.name == name)
}

fn display_list(items: &[impl AsRef<str>]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn tool_available(name: &str) -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    let path_entries = env::split_paths(&path);
    #[cfg(windows)]
    {
        let extensions = env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned())
            .split(';')
            .map(|extension| extension.trim_start_matches('.').to_owned())
            .collect::<Vec<_>>();
        path_entries.into_iter().any(|directory| {
            let candidate = directory.join(name);
            executable_path(&candidate)
                || extensions
                    .iter()
                    .any(|extension| executable_path(&candidate.with_extension(extension)))
        })
    }
    #[cfg(not(windows))]
    {
        path_entries
            .into_iter()
            .any(|directory| executable_path(&directory.join(name)))
    }
}

fn availability(name: &str) -> &'static str {
    if tool_available(name) {
        "available"
    } else {
        "missing"
    }
}

fn executable_path(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(windows)]
    {
        path.is_file()
    }
}

fn default_config_path() -> PathBuf {
    if cfg!(target_os = "windows") {
        env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ws")
            .join("config.toml")
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library")
            .join("Application Support")
            .join("ws")
            .join("config.toml")
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ws")
            .join("config.toml")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_help_lists_commands_and_global_options() {
        let mut root = Cli::command();
        let mut root_help = Vec::new();
        root.write_help(&mut root_help).unwrap();
        let root_help = String::from_utf8(root_help).unwrap();
        assert!(root_help.contains("info"));
        assert!(root_help.contains("workspace"));
        assert!(root_help.contains("infra"));
        assert!(root_help.contains("module"));
        assert!(root_help.contains("--max-memory-mib"));

        for (name, commands) in [
            ("workspace", &["list", "build", "start"][..]),
            ("infra", &["info", "start", "stop", "status"][..]),
        ] {
            let subcommand = root.find_subcommand_mut(name).unwrap();
            let mut help = Vec::new();
            subcommand.write_help(&mut help).unwrap();
            let help = String::from_utf8(help).unwrap();
            for command in commands {
                assert!(help.contains(command));
            }
        }

        let module_help = root.find_subcommand_mut("module").unwrap();
        let mut module_help_text = Vec::new();
        module_help.write_help(&mut module_help_text).unwrap();
        let module_help_text = String::from_utf8(module_help_text).unwrap();
        for action in [
            "list", "info", "enable", "disable", "deps", "tune", "validate",
        ] {
            assert!(module_help_text.contains(action));
        }
    }

    #[test]
    fn workspace_manifest_loads_projects_and_infrastructure_paths() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir_all(root.join("apps/web")).unwrap();
        fs::create_dir_all(root.join("charts")).unwrap();
        fs::write(root.join("compose.yaml"), "services: {}\n").unwrap();
        fs::write(
            root.join("skaffold.yaml"),
            "apiVersion: skaffold/v4beta14\nkind: Config\n",
        )
        .unwrap();
        fs::write(
            root.join(WORKSPACE_MANIFEST),
            r#"
[workspace.targets]
frontend = [{ name = "web", path = "apps/web", build = ["echo", "build"], start = ["echo", "start"] }]

[infra]
compose_file = "compose.yaml"
skaffold_file = "skaffold.yaml"
chart_directory = "charts"
default_profiles = ["infra"]

[infra.compose_profiles]
infra = ["postgres", "redis"]
"#,
        )
        .unwrap();

        let store = WorkspaceStore::load(Some(root.to_path_buf()), None, None).unwrap();
        assert!(store.compose_file.ends_with("compose.yaml"));
        assert!(store.skaffold_file.ends_with("skaffold.yaml"));
        assert_eq!(store.manifest.workspace.targets["frontend"][0].name, "web");
        assert_eq!(
            selected_profiles(&store, Vec::new()).unwrap(),
            vec!["infra".to_owned()]
        );
        validate_services(&store, &["infra".to_owned()], &["postgres".to_owned()]).unwrap();
        assert!(validate_services(&store, &["infra".to_owned()], &["mariadb".to_owned()]).is_err());
    }

    #[test]
    fn skaffold_deployment_requires_explicit_context() {
        assert!(required_context(None).is_err());
        assert_eq!(
            required_context(Some("minikube".to_owned())).unwrap(),
            "minikube"
        );
    }

    #[test]
    fn total_budget_counts_concurrent_workers() {
        let mut config = Config::default();
        let discovery = config.modules.get_mut("asset-discovery").unwrap();
        discovery.enabled = true;
        discovery.memory_mib = 300;
        discovery.concurrency = 2;
        assert!(ensure_total_budget(&config, 599).is_err());
        assert!(ensure_total_budget(&config, 600).is_ok());
    }

    #[test]
    fn downstream_enabled_modules_block_disable() {
        let mut config = Config::default();
        config.modules.get_mut("asset-discovery").unwrap().enabled = true;
        config.modules.get_mut("risk-finding").unwrap().enabled = true;
        config
            .modules
            .get_mut("risk-prioritization")
            .unwrap()
            .enabled = true;
        assert_eq!(
            downstream_enabled(&config, "asset-discovery").unwrap(),
            vec!["risk-finding".to_owned(), "risk-prioritization".to_owned()]
        );
    }

    #[test]
    fn unknown_configured_modules_are_plugins() {
        let mut config = Config::default();
        config.modules.insert(
            "customer-plugin".to_owned(),
            ModuleState {
                version: Some("2.1.0".to_owned()),
                ..ModuleState::default()
            },
        );
        assert!(builtin("customer-plugin").is_none());
        assert_eq!(
            config.modules["customer-plugin"].version.as_deref(),
            Some("2.1.0")
        );
    }

    #[test]
    fn dependency_closure_includes_transitive_prerequisites() {
        let config = Config::default();
        let state = config.modules.get("risk-prioritization").unwrap();
        let (_, dependencies) = dependency_closure(&config, "risk-prioritization", state).unwrap();
        assert_eq!(
            dependencies,
            vec!["asset-discovery".to_owned(), "risk-finding".to_owned()]
        );
    }

    #[test]
    fn config_round_trips_and_replaces_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let mut store = ConfigStore::load(Some(path.clone())).unwrap();
        store.state_mut("risk-finding").unwrap().enabled = true;
        store.save().unwrap();

        let mut reloaded = ConfigStore::load(Some(path)).unwrap();
        assert!(reloaded.state("risk-finding").unwrap().enabled);
        reloaded.state_mut("risk-finding").unwrap().enabled = false;
        reloaded.save().unwrap();

        let final_config = ConfigStore::load(Some(reloaded.path.clone())).unwrap();
        assert!(!final_config.state("risk-finding").unwrap().enabled);
    }
}
