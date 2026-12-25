use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, ExitStatus};

mod agents;
use agents::AgentCommand;

const CONFIG_SCHEMA_VERSION: u32 = 1;
const DEFAULT_MAX_MEMORY_MIB: u64 = 1024;
const WORKSPACE_MANIFEST: &str = "ws.toml";
const COMPONENT_ACTIONS: &[&str] = &[
    "install", "version", "check", "deps", "lint", "test", "build", "upgrade", "deploy",
];

#[derive(Parser)]
#[command(
    name = "ws",
    version,
    about = "Manage workspace components and worker modules"
)]
struct Cli {
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,
    #[arg(long, global = true, value_name = "DIR")]
    agent_home: Option<PathBuf>,
    #[arg(long, global = true, value_name = "MIB", default_value_t = DEFAULT_MAX_MEMORY_MIB)]
    max_memory_mib: u64,
    #[arg(
        short = 'w',
        long,
        global = true,
        value_name = "DIR",
        help = "Select one workspace root for this command"
    )]
    workspace: Option<PathBuf>,
    #[arg(long = "workspace-profile", global = true, value_name = "NAME", conflicts_with_all = ["workspace", "all_workspaces"])]
    profile: Option<String>,
    #[arg(long, global = true, conflicts_with = "workspace")]
    all_workspaces: bool,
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
    /// Initialize a workspace with a starter ws.toml; never overwrites an existing manifest.
    Init,
    /// Manage named workspace profiles and the active workspace.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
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
    /// Run configured component lifecycle, quality, upgrade, or deploy actions.
    Component {
        #[command(subcommand)]
        command: ComponentCommand,
    },
    /// Run a component's configured deploy action.
    Deploy {
        /// Component name from ws.toml, such as infra, api, frontend, backend, or chart.
        component: String,
    },
    /// Generate, edit, import, validate, and install reusable AI agent profiles.
    Agent {
        #[command(subcommand)]
        command: AgentCommand,
    },
    #[command(about = "Inspect and configure worker modules")]
    Module {
        /// Inspect and configure worker modules.
        #[command(subcommand)]
        command: ModuleCommand,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Manage saved workspace profiles.
    Profile {
        #[command(subcommand)]
        command: ProfileCommand,
    },
}

#[derive(Subcommand)]
enum ProfileCommand {
    /// List profiles and mark the active profile.
    List,
    /// Register a workspace directory under a profile name.
    Add { name: String, path: PathBuf },
    /// Set the active workspace profile.
    Use { name: String },
    /// Show a profile, or the active profile if no name is given.
    Show { name: Option<String> },
    /// Remove a profile and clear it if it is active.
    Remove { name: String },
}

#[derive(Clone, Subcommand)]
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

#[derive(Clone, Subcommand)]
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

#[derive(Clone, Subcommand)]
enum ComponentCommand {
    /// List components and the actions configured for each.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Run one configured action for a component.
    Run {
        name: String,
        #[arg(value_enum)]
        action: ComponentAction,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ComponentAction {
    Install,
    Version,
    Check,
    Deps,
    Lint,
    Test,
    Build,
    Upgrade,
    Deploy,
}

impl ComponentAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Version => "version",
            Self::Check => "check",
            Self::Deps => "deps",
            Self::Lint => "lint",
            Self::Test => "test",
            Self::Build => "build",
            Self::Upgrade => "upgrade",
            Self::Deploy => "deploy",
        }
    }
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
    #[serde(default)]
    workspace_profiles: BTreeMap<String, WorkspaceProfile>,
    #[serde(default)]
    active_profile: Option<String>,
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
            workspace_profiles: BTreeMap::new(),
            active_profile: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct WorkspaceProfile {
    path: PathBuf,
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
    components: BTreeMap<String, WorkspaceComponent>,
}

#[derive(Clone, Debug, Deserialize)]
struct WorkspaceComponent {
    path: PathBuf,
    #[serde(default)]
    actions: BTreeMap<String, Vec<String>>,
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
        for (name, component) in &manifest.workspace.components {
            for action in component.actions.keys() {
                if !COMPONENT_ACTIONS.contains(&action.as_str()) {
                    bail!(
                        "unknown action '{action}' for component '{name}'; supported actions: {}",
                        COMPONENT_ACTIONS.join(", ")
                    );
                }
            }
        }
        let compose_file = compose_override.unwrap_or_else(|| manifest.infra.compose_file.clone());
        let skaffold_file =
            skaffold_override.unwrap_or_else(|| manifest.infra.skaffold_file.clone());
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

    fn compose_file(&self) -> Result<PathBuf> {
        resolve_workspace_path(&self.root, self.compose_file.clone(), "infra.compose_file")
    }

    fn skaffold_file(&self) -> Result<PathBuf> {
        resolve_workspace_path(
            &self.root,
            self.skaffold_file.clone(),
            "infra.skaffold_file",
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
    let Cli {
        config,
        agent_home,
        max_memory_mib,
        workspace,
        profile,
        all_workspaces,
        compose_file,
        skaffold_file,
        command,
    } = Cli::parse();
    match command {
        Command::Info => print_cli_info()?,
        Command::Init => {
            if all_workspaces {
                bail!("`ws init` operates on one workspace; omit --all-workspaces");
            }
            let root = match (workspace, profile) {
                (Some(workspace), None) => workspace,
                (workspace, profile) => {
                    let config_store = ConfigStore::load(config)?;
                    selected_workspace(&config_store, workspace, profile, false)?
                }
            };
            init_workspace(&root)?;
        }
        Command::Config { command } => {
            reject_workspace_selection(workspace, profile, all_workspaces)?;
            let mut store = ConfigStore::load(config)?;
            run_config(&mut store, command)?;
        }
        Command::Workspace {
            command: WorkspaceCommand::List { json: true },
        } => {
            let config_store = ConfigStore::load(config)?;
            let workspaces = select_workspaces(&config_store, workspace, profile, all_workspaces)?;
            list_json_for_workspaces(
                &workspaces,
                compose_file.as_ref(),
                skaffold_file.as_ref(),
                |store| Ok(serde_json::Value::Array(workspace_items(store))),
            )?;
        }
        Command::Workspace { command } => {
            let config_store = ConfigStore::load(config)?;
            let workspaces = select_workspaces(&config_store, workspace, profile, all_workspaces)?;
            run_for_workspaces(
                &workspaces,
                compose_file.as_ref(),
                skaffold_file.as_ref(),
                |store| run_workspace(store, command.clone()),
            )?;
        }
        Command::Infra { command } => {
            let config_store = ConfigStore::load(config)?;
            let workspaces = select_workspaces(&config_store, workspace, profile, all_workspaces)?;
            run_for_workspaces(
                &workspaces,
                compose_file.as_ref(),
                skaffold_file.as_ref(),
                |store| run_infra(store, command.clone()),
            )?;
        }
        Command::Component {
            command: ComponentCommand::List { json: true },
        } => {
            let config_store = ConfigStore::load(config)?;
            let workspaces = select_workspaces(&config_store, workspace, profile, all_workspaces)?;
            list_json_for_workspaces(
                &workspaces,
                compose_file.as_ref(),
                skaffold_file.as_ref(),
                component_items,
            )?;
        }
        Command::Component { command } => {
            let config_store = ConfigStore::load(config)?;
            let workspaces = select_workspaces(&config_store, workspace, profile, all_workspaces)?;
            run_for_workspaces(
                &workspaces,
                compose_file.as_ref(),
                skaffold_file.as_ref(),
                |store| run_component_command(store, command.clone()),
            )?;
        }
        Command::Deploy { component } => {
            let config_store = ConfigStore::load(config)?;
            let workspaces = select_workspaces(&config_store, workspace, profile, all_workspaces)?;
            run_for_workspaces(
                &workspaces,
                compose_file.as_ref(),
                skaffold_file.as_ref(),
                |store| run_component(store, &component, ComponentAction::Deploy),
            )?;
        }
        Command::Agent { command } => {
            let catalog = agent_home.unwrap_or_else(agents::default_catalog_path);
            if matches!(&command, AgentCommand::Copy { .. }) {
                let config_store = ConfigStore::load(config)?;
                let workspaces =
                    select_workspaces(&config_store, workspace, profile, all_workspaces)?;
                run_for_workspace_paths(&workspaces, |root| {
                    agents::copy_to_workspace(&catalog, &command, root)
                })?;
            } else {
                reject_workspace_selection(workspace, profile, all_workspaces)?;
                agents::run_catalog(&catalog, command)?;
            }
        }
        Command::Module { command } => {
            reject_workspace_selection(workspace, profile, all_workspaces)?;
            let mut store = ConfigStore::load(config)?;
            run_module(&mut store, command, max_memory_mib)?;
        }
    }
    Ok(())
}

fn init_workspace(path: &Path) -> Result<()> {
    init_workspace_from_template(path, &default_workspace_template_path())
}

fn init_workspace_from_template(path: &Path, template_path: &Path) -> Result<()> {
    fs::create_dir_all(path)
        .with_context(|| format!("failed to create workspace directory {}", path.display()))?;
    let root = path
        .canonicalize()
        .with_context(|| format!("failed to resolve workspace directory {}", path.display()))?;
    let manifest_path = root.join(WORKSPACE_MANIFEST);
    let template = workspace_manifest_template_from(template_path)?;
    let mut temporary = tempfile::NamedTempFile::new_in(&root).with_context(|| {
        format!(
            "failed to create a temporary manifest in {}",
            root.display()
        )
    })?;
    temporary
        .write_all(&template)
        .context("failed to write workspace manifest template")?;
    temporary
        .persist_noclobber(&manifest_path)
        .map_err(|error| error.error)
        .with_context(|| {
            format!(
                "failed to create {}; it may already exist",
                manifest_path.display()
            )
        })?;
    println!("Initialized workspace at {}", manifest_path.display());
    Ok(())
}

fn workspace_manifest_template_from(path: &Path) -> Result<Vec<u8>> {
    match fs::read(path) {
        Ok(contents) => Ok(contents),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(include_bytes!("../templates/ws.toml").to_vec())
        }
        Err(error) => Err(error)
            .with_context(|| format!("failed to read workspace template {}", path.display())),
    }
}

fn run_config(store: &mut ConfigStore, command: ConfigCommand) -> Result<()> {
    match command {
        ConfigCommand::Profile { command } => match command {
            ProfileCommand::List => {
                if store.config.workspace_profiles.is_empty() {
                    println!("No workspace profiles configured.");
                } else {
                    println!("{:<20} {:<8} WORKSPACE", "PROFILE", "ACTIVE");
                    for (name, profile) in &store.config.workspace_profiles {
                        println!(
                            "{:<20} {:<8} {}",
                            name,
                            if store.config.active_profile.as_deref() == Some(name) {
                                "*"
                            } else {
                                ""
                            },
                            profile.path.display()
                        );
                    }
                }
            }
            ProfileCommand::Add { name, path } => {
                validate_profile_name(&name)?;
                if store.config.workspace_profiles.contains_key(&name) {
                    bail!("workspace profile '{name}' already exists");
                }
                let path = path.canonicalize().with_context(|| {
                    format!("workspace directory {} does not exist", path.display())
                })?;
                if !path.is_dir() {
                    bail!(
                        "workspace profile path is not a directory: {}",
                        path.display()
                    );
                }
                store
                    .config
                    .workspace_profiles
                    .insert(name.clone(), WorkspaceProfile { path: path.clone() });
                store.save()?;
                println!("Added workspace profile '{name}' at {}", path.display());
            }
            ProfileCommand::Use { name } => {
                if !store.config.workspace_profiles.contains_key(&name) {
                    bail!("unknown workspace profile '{name}'");
                }
                store.config.active_profile = Some(name.clone());
                store.save()?;
                println!("Active workspace profile: {name}");
            }
            ProfileCommand::Show { name } => {
                let name = name
                    .or_else(|| store.config.active_profile.clone())
                    .context("no active profile; choose one with `ws config profile use`")?;
                let profile = store
                    .config
                    .workspace_profiles
                    .get(&name)
                    .with_context(|| format!("unknown workspace profile '{name}'"))?;
                println!("Profile: {name}");
                println!("Workspace: {}", profile.path.display());
                if store.config.active_profile.as_deref() == Some(&name) {
                    println!("Active: yes");
                }
            }
            ProfileCommand::Remove { name } => {
                if store.config.workspace_profiles.remove(&name).is_none() {
                    bail!("unknown workspace profile '{name}'");
                }
                if store.config.active_profile.as_deref() == Some(&name) {
                    store.config.active_profile = None;
                }
                store.save()?;
                println!("Removed workspace profile '{name}'.");
            }
        },
    }
    Ok(())
}

fn validate_profile_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
    {
        bail!("profile names may contain only ASCII letters, digits, '_' and '-'");
    }
    Ok(())
}

fn list_json_for_workspaces(
    workspaces: &[PathBuf],
    compose_override: Option<&PathBuf>,
    skaffold_override: Option<&PathBuf>,
    mut items_for_workspace: impl FnMut(&WorkspaceStore) -> Result<serde_json::Value>,
) -> Result<()> {
    let mut grouped_items = Vec::new();
    run_for_workspaces(workspaces, compose_override, skaffold_override, |store| {
        grouped_items.push(serde_json::json!({
            "workspace": store.root,
            "items": items_for_workspace(store)?,
        }));
        Ok(())
    })?;

    if grouped_items.len() == 1 {
        println!(
            "{}",
            serde_json::to_string_pretty(&grouped_items[0]["items"])?
        );
    } else {
        println!("{}", serde_json::to_string_pretty(&grouped_items)?);
    }
    Ok(())
}

fn select_workspaces(
    store: &ConfigStore,
    workspace: Option<PathBuf>,
    profile: Option<String>,
    all_workspaces: bool,
) -> Result<Vec<PathBuf>> {
    if all_workspaces && (workspace.is_some() || profile.is_some()) {
        bail!("--all-workspaces cannot be combined with --workspace or --workspace-profile");
    }
    if workspace.is_some() && profile.is_some() {
        bail!("choose either --workspace or --workspace-profile, not both");
    }
    if all_workspaces {
        let mut seen = BTreeSet::new();
        let workspaces = store
            .config
            .workspace_profiles
            .values()
            .filter_map(|profile| {
                if seen.insert(profile.path.clone()) {
                    Some(profile.path.clone())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        if workspaces.is_empty() {
            bail!("no workspace profiles are configured; add one with `ws config profile add`");
        }
        return Ok(workspaces);
    }

    if let Some(workspace) = workspace {
        return Ok(vec![workspace]);
    }
    let profile_name = profile.or_else(|| store.config.active_profile.clone());
    match profile_name {
        Some(name) => store
            .config
            .workspace_profiles
            .get(&name)
            .map(|profile| vec![profile.path.clone()])
            .with_context(|| format!("unknown workspace profile '{name}'")),
        None => Ok(Vec::new()),
    }
}

fn selected_workspace(
    store: &ConfigStore,
    workspace: Option<PathBuf>,
    profile: Option<String>,
    all_workspaces: bool,
) -> Result<PathBuf> {
    if all_workspaces {
        bail!("`ws init` operates on one workspace; omit --all-workspaces");
    }
    let selected = select_workspaces(store, workspace, profile, false)?;
    match selected.as_slice() {
        [workspace] => Ok(workspace.clone()),
        [] => env::current_dir().context("failed to get current directory"),
        _ => bail!("expected exactly one selected workspace"),
    }
}

fn reject_workspace_selection(
    workspace: Option<PathBuf>,
    profile: Option<String>,
    all_workspaces: bool,
) -> Result<()> {
    if workspace.is_some() || profile.is_some() || all_workspaces {
        bail!("workspace selection options do not apply to this command");
    }
    Ok(())
}

fn run_for_workspaces(
    workspaces: &[PathBuf],
    compose_override: Option<&PathBuf>,
    skaffold_override: Option<&PathBuf>,
    mut operation: impl FnMut(&WorkspaceStore) -> Result<()>,
) -> Result<()> {
    run_for_workspace_paths(workspaces, |root| {
        let store = WorkspaceStore::load(
            Some(root.to_path_buf()),
            compose_override.cloned(),
            skaffold_override.cloned(),
        )?;
        operation(&store)
    })
}

fn run_for_workspace_paths(
    workspaces: &[PathBuf],
    mut operation: impl FnMut(&Path) -> Result<()>,
) -> Result<()> {
    let roots = if workspaces.is_empty() {
        vec![env::current_dir().context("failed to get current directory")?]
    } else {
        workspaces.to_vec()
    };
    let total = roots.len();
    let mut failures = 0;

    for root in roots {
        if total > 1 {
            eprintln!("workspace: {}", root.display());
        }
        if let Err(error) = operation(&root) {
            eprintln!("error: workspace {}: {error:#}", root.display());
            failures += 1;
        }
    }

    if failures > 0 {
        bail!("{failures} of {total} workspace(s) failed");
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
        ("config", "Configuration commands"),
        ("agent", "Agent commands"),
        ("workspace", "Workspace commands"),
        ("infra", "Infrastructure commands"),
        ("component", "Component commands"),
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

fn run_component_command(store: &WorkspaceStore, command: ComponentCommand) -> Result<()> {
    match command {
        ComponentCommand::List { json } => list_components(store, json),
        ComponentCommand::Run { name, action } => run_component(store, &name, action),
    }
}

fn list_components(store: &WorkspaceStore, json: bool) -> Result<()> {
    let components = component_items(store)?;

    if json {
        println!("{}", serde_json::to_string_pretty(&components)?);
    } else if components.as_array().is_some_and(|items| items.is_empty()) {
        println!("No components configured in ws.toml.");
    } else {
        println!("{:<20} {:<32} ACTIONS", "COMPONENT", "PATH");
        for (name, component) in &store.manifest.workspace.components {
            println!(
                "{:<20} {:<32} {}",
                name,
                component.path.display(),
                display_list(
                    &component
                        .actions
                        .keys()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                )
            );
        }
    }
    Ok(())
}

fn component_items(store: &WorkspaceStore) -> Result<serde_json::Value> {
    Ok(serde_json::Value::Array(
        store
            .manifest
            .workspace
            .components
            .iter()
            .map(|(name, component)| {
                serde_json::json!({
                    "name": name,
                    "path": component.path,
                    "actions": component.actions.keys().collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>(),
    ))
}

fn run_component(store: &WorkspaceStore, name: &str, action: ComponentAction) -> Result<()> {
    let component = store
        .manifest
        .workspace
        .components
        .get(name)
        .with_context(|| format!("unknown component '{name}'; run `ws component list`"))?;
    let action_name = action.as_str();
    let command = component.actions.get(action_name).with_context(|| {
        format!("component '{name}' has no '{action_name}' action configured in ws.toml")
    })?;
    let (program, args) = command
        .split_first()
        .filter(|(program, _)| !program.is_empty())
        .with_context(|| format!("component '{name}' action '{action_name}' command is empty"))?;
    let cwd = resolve_workspace_path(
        &store.root,
        component.path.clone(),
        &format!("workspace.components.{name}.path"),
    )?;
    if !cwd.is_dir() {
        bail!(
            "component '{name}' path is not a directory: {}",
            cwd.display()
        );
    }
    run_process(program, args, &cwd)
        .with_context(|| format!("{action_name} failed for component '{name}'"))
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
                    store.skaffold_file()?.to_string_lossy().into_owned(),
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
                    store.skaffold_file()?.to_string_lossy().into_owned(),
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
    let targets = workspace_items(store);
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

fn workspace_items(store: &WorkspaceStore) -> Vec<serde_json::Value> {
    store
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
        .collect::<Vec<_>>()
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
            println!("Compose file: {}", store.compose_file()?.display());
            println!("Skaffold file: {}", store.skaffold_file()?.display());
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
            let mut args = compose_args(store, &profiles)?;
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
                    store.skaffold_file()?.to_string_lossy().into_owned(),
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
            let mut args = compose_args(store, &profiles)?;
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
                    store.skaffold_file()?.to_string_lossy().into_owned(),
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
            let mut args = compose_args(store, &profiles)?;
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

fn compose_args(store: &WorkspaceStore, profiles: &[String]) -> Result<Vec<String>> {
    let mut args = vec![
        "compose".to_owned(),
        "--file".to_owned(),
        store.compose_file()?.to_string_lossy().into_owned(),
    ];
    for profile in profiles {
        args.push("--profile".to_owned());
        args.push(profile.clone());
    }
    Ok(args)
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

fn default_workspace_template_path() -> PathBuf {
    let home = if cfg!(target_os = "windows") {
        env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"))
    } else {
        env::var_os("HOME")
    }
    .map(PathBuf::from)
    .unwrap_or_else(|| PathBuf::from("."));
    home.join(".ws").join(".ws.toml")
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
        assert!(root_help.contains("component"));
        assert!(root_help.contains("deploy"));
        assert!(root_help.contains("config"));
        assert!(root_help.contains("init"));
        assert!(root_help.contains("module"));
        assert!(root_help.contains("--max-memory-mib"));
        assert!(root_help.contains("-w, --workspace"));

        for (name, commands) in [
            ("workspace", &["list", "build", "start"][..]),
            ("infra", &["info", "start", "stop", "status"][..]),
            ("component", &["list", "run"][..]),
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
        assert_eq!(
            COMPONENT_ACTIONS,
            &[
                "install", "version", "check", "deps", "lint", "test", "build", "upgrade", "deploy"
            ]
        );
    }

    #[test]
    fn cli_accepts_one_workspace_option_and_component_actions() {
        let cli =
            Cli::try_parse_from(["ws", "-w", "workspace-a", "component", "run", "api", "lint"])
                .unwrap();
        assert_eq!(cli.workspace, Some(PathBuf::from("workspace-a")));
        assert!(matches!(
            cli.command,
            Command::Component {
                command: ComponentCommand::Run {
                    name,
                    action: ComponentAction::Lint,
                }
            } if name == "api"
        ));
        assert!(
            Cli::try_parse_from([
                "ws",
                "-w",
                "workspace-a",
                "--all-workspaces",
                "component",
                "list",
            ])
            .is_err()
        );
        let cli =
            Cli::try_parse_from(["ws", "--workspace-profile", "staging", "component", "list"])
                .unwrap();
        assert_eq!(cli.profile.as_deref(), Some("staging"));
    }

    #[test]
    fn init_creates_a_minimal_manifest_without_overwriting() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("new-workspace");
        let no_user_template = directory.path().join("missing-template.toml");
        init_workspace_from_template(&root, &no_user_template).unwrap();
        let manifest_path = root.join(WORKSPACE_MANIFEST);
        let contents = fs::read_to_string(&manifest_path).unwrap();
        let store = WorkspaceStore::load(Some(root.clone()), None, None).unwrap();
        assert!(store.manifest.workspace.targets.is_empty());
        assert!(store.manifest.workspace.components.is_empty());
        assert!(init_workspace(&root).is_err());
        assert_eq!(fs::read_to_string(manifest_path).unwrap(), contents);
    }

    #[test]
    fn init_template_uses_user_seed_and_has_a_bundled_fallback() {
        let directory = tempfile::tempdir().unwrap();
        let custom = directory.path().join(".ws/.ws.toml");
        fs::create_dir_all(custom.parent().unwrap()).unwrap();
        fs::write(&custom, "[workspace]\n# User defaults\n").unwrap();
        assert_eq!(
            workspace_manifest_template_from(&custom).unwrap(),
            b"[workspace]\n# User defaults\n"
        );
        let workspace = directory.path().join("initialized-with-user-template");
        init_workspace_from_template(&workspace, &custom).unwrap();
        assert_eq!(
            fs::read_to_string(workspace.join(WORKSPACE_MANIFEST)).unwrap(),
            "[workspace]\n# User defaults\n"
        );

        let missing = directory.path().join("missing.toml");
        assert_eq!(
            workspace_manifest_template_from(&missing).unwrap(),
            include_bytes!("../templates/ws.toml")
        );
    }

    #[test]
    fn workspace_profiles_choose_one_by_default_and_all_only_explicitly() {
        let directory = tempfile::tempdir().unwrap();
        let workspace_a = directory.path().join("workspace-a");
        let workspace_b = directory.path().join("workspace-b");
        fs::create_dir_all(&workspace_a).unwrap();
        fs::create_dir_all(&workspace_b).unwrap();

        let mut store = ConfigStore::load(Some(directory.path().join("config.toml"))).unwrap();
        store.config.workspace_profiles.insert(
            "alpha".to_owned(),
            WorkspaceProfile {
                path: workspace_a.clone(),
            },
        );
        store.config.workspace_profiles.insert(
            "alpha-copy".to_owned(),
            WorkspaceProfile {
                path: workspace_a.clone(),
            },
        );
        store.config.workspace_profiles.insert(
            "beta".to_owned(),
            WorkspaceProfile {
                path: workspace_b.clone(),
            },
        );
        store.config.active_profile = Some("alpha".to_owned());

        assert_eq!(
            select_workspaces(&store, None, None, false).unwrap(),
            vec![workspace_a.clone()]
        );
        assert_eq!(
            select_workspaces(&store, None, Some("beta".to_owned()), false).unwrap(),
            vec![workspace_b.clone()]
        );
        assert_eq!(
            select_workspaces(&store, None, None, true).unwrap(),
            vec![workspace_a, workspace_b]
        );
    }

    #[test]
    fn profile_commands_register_select_and_remove_workspace_profiles() {
        let directory = tempfile::tempdir().unwrap();
        let workspace = directory.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let mut store = ConfigStore::load(Some(directory.path().join("config.toml"))).unwrap();

        run_config(
            &mut store,
            ConfigCommand::Profile {
                command: ProfileCommand::Add {
                    name: "dev".to_owned(),
                    path: workspace.clone(),
                },
            },
        )
        .unwrap();
        run_config(
            &mut store,
            ConfigCommand::Profile {
                command: ProfileCommand::Use {
                    name: "dev".to_owned(),
                },
            },
        )
        .unwrap();
        assert_eq!(store.config.active_profile.as_deref(), Some("dev"));
        assert_eq!(
            select_workspaces(&store, None, None, false).unwrap(),
            vec![workspace.canonicalize().unwrap()]
        );

        run_config(
            &mut store,
            ConfigCommand::Profile {
                command: ProfileCommand::Remove {
                    name: "dev".to_owned(),
                },
            },
        )
        .unwrap();
        assert!(store.config.active_profile.is_none());
        assert!(store.config.workspace_profiles.is_empty());
    }

    #[test]
    fn multi_workspace_execution_continues_after_a_failure() {
        let directory = tempfile::tempdir().unwrap();
        let mut roots = Vec::new();
        for name in ["workspace-a", "workspace-b"] {
            let root = directory.path().join(name);
            fs::create_dir_all(root.join("charts")).unwrap();
            fs::write(root.join("compose.yaml"), "services: {}\n").unwrap();
            fs::write(root.join("skaffold.yaml"), "kind: Config\n").unwrap();
            fs::write(
                root.join(WORKSPACE_MANIFEST),
                r#"
[infra]
compose_file = "compose.yaml"
skaffold_file = "skaffold.yaml"
chart_directory = "charts"
"#,
            )
            .unwrap();
            roots.push(root);
        }

        let mut attempted = Vec::new();
        let result = run_for_workspaces(&roots, None, None, |store| {
            attempted.push(store.root.clone());
            if store.root.ends_with("workspace-a") {
                bail!("test failure");
            }
            Ok(())
        });

        assert!(result.is_err());
        assert_eq!(attempted.len(), 2);
        assert!(attempted[0].ends_with("workspace-a"));
        assert!(attempted[1].ends_with("workspace-b"));
    }

    #[test]
    fn workspace_manifest_loads_projects_and_infrastructure_paths() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir_all(root.join("apps/web")).unwrap();
        fs::create_dir_all(root.join("apps/api")).unwrap();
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

[workspace.components.api]
path = "apps/api"

[workspace.components.api.actions]
install = ["cargo", "fetch"]
version = ["cargo", "--version"]
lint = ["cargo", "clippy", "--all-targets", "--all-features"]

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
            store.manifest.workspace.components["api"].actions["lint"],
            ["cargo", "clippy", "--all-targets", "--all-features"]
        );
        run_component(&store, "api", ComponentAction::Version).unwrap();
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
        store.config.workspace_profiles.insert(
            "dev".to_owned(),
            WorkspaceProfile {
                path: directory.path().to_path_buf(),
            },
        );
        store.config.active_profile = Some("dev".to_owned());
        store.save().unwrap();

        let mut reloaded = ConfigStore::load(Some(path)).unwrap();
        assert!(reloaded.state("risk-finding").unwrap().enabled);
        assert_eq!(reloaded.config.active_profile.as_deref(), Some("dev"));
        assert_eq!(
            reloaded.config.workspace_profiles["dev"].path.as_path(),
            directory.path()
        );
        reloaded.state_mut("risk-finding").unwrap().enabled = false;
        reloaded.save().unwrap();

        let final_config = ConfigStore::load(Some(reloaded.path.clone())).unwrap();
        assert!(!final_config.state("risk-finding").unwrap().enabled);
    }
}
