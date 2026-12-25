# `ws` command reference

This reference lists the commands currently implemented by `ws`, grouped by
configuration, agent catalog, workspace, infrastructure, component, and
module/plugin areas.

```text
ws [GLOBAL OPTIONS] <COMMAND>
```

## Global options

These options are accepted for all command groups:

| Long option | Value | Description |
| --- | --- | --- |
| `--config <PATH>` | TOML file | User settings, workspace profiles, and module/plugin state. Defaults to the platform-specific user config path described below. |
| `--agent-home <PATH>` | Directory | Override the local reusable agent/reference catalog directory. |
| `--max-memory-mib <MIB>` | MiB | Maximum combined memory estimate for enabled modules. Defaults to `1024`. |
| `-w`, `--workspace <DIR>` | Directory | Select one workspace root for this invocation. |
| `--workspace-profile <NAME>` | Profile name | Select one registered workspace profile for this invocation, overriding the active profile. |
| `--all-workspaces` | — | Explicitly run the command for every registered workspace profile. Cannot be combined with `--workspace` or `--workspace-profile`. |
| `--compose-file <PATH>` | Path | Override `infra.compose_file` from `ws.toml`. |
| `--skaffold-file <PATH>` | Path | Override `infra.skaffold_file` from `ws.toml`. |

Options with values may be written as `--option value` or `--option=value`.
Other than `-w` for `--workspace`, the CLI does not define short aliases for
these configurable options. Use `-h`/`--help` for command help; `-V`/`--version`
shows the version at the top-level CLI.

Normal commands target only one workspace: an explicit `--workspace` or
`--workspace-profile`, otherwise the active profile selected by
`ws config profile use`, otherwise the current directory. `--workspace` and
`--workspace-profile` are mutually exclusive. `--all-workspaces` is the
explicit batch mode. Batch commands run sequentially, continue after
per-workspace failures, and exit unsuccessfully after reporting them. Duplicate
profile paths are run only once. For JSON list commands, one workspace returns
an array; multiple workspaces return an array of objects with `workspace` and
`items` fields.

## Top-level commands

| Command | Description |
| --- | --- |
| `ws info` | Show CLI usage, global options, command groups, and nested help. |
| `ws init` | Create a starter `ws.toml` in the selected workspace; never overwrites an existing manifest. |
| `ws config profile ...` | Register workspaces and list, show, select, or remove named profiles. |
| `ws workspace ...` | List, build, or start configured workspace projects. |
| `ws infra ...` | Inspect and manage Compose services or run the Skaffold pipeline. |
| `ws component ...` | List workspace components and run their configured lifecycle or quality actions. |
| `ws deploy <NAME>` | Run the named component's configured deploy action. |
| `ws agent ...` | Generate, edit, validate, import, and install portable agent profiles. |
| `ws module ...` | Inspect and configure built-in modules and plugin modules. |
| `ws help [COMMAND]` | Show help for the CLI or a command. The same help is available with `--help`. |

## Initialization and workspace profiles

`ws init` creates only a starter manifest. It does not discover projects,
install tools, or run commands. It can initialize the current directory, the
active profile's directory, or an explicit directory:

```sh
ws init
ws init --workspace ./platform
```

Register multiple workspaces, then choose one active profile. Normal commands
operate on only that one workspace:

```sh
ws config profile add dev ./platform-dev
ws config profile add prod ./platform-prod
ws config profile list
ws config profile use dev
ws component list
ws --workspace-profile prod component list
ws -w ./one-off-workspace component list
```

| Profile command | Description |
| --- | --- |
| `ws config profile add <NAME> <DIR>` | Register a workspace directory. |
| `ws config profile list` | List profiles and mark the active profile. |
| `ws config profile show [NAME]` | Show a named profile or the active profile. |
| `ws config profile use <NAME>` | Persist the active profile. |
| `ws config profile remove <NAME>` | Remove a profile; clears it if active. |

Run a workspace command against all registered workspaces only when explicitly
requested:

```sh
ws --all-workspaces component run backend test
ws --all-workspaces deploy infra
```

The profile registry and active profile are stored in the user config file
selected by `--config` or its platform default. Profiles store canonical
workspace directory paths. `ws config profile add` requires an existing
directory; run `ws init` to create its manifest. `ws config profile remove`
also clears the active selection if it removes that profile.

The workspace-specific portion of that TOML config looks like:

```toml
active_profile = "dev"

[workspace_profiles.dev]
path = "/absolute/path/to/platform-dev"

[workspace_profiles.prod]
path = "/absolute/path/to/platform-prod"
```

## Agent catalog commands

The agent catalog stores portable Markdown profiles and imported reference
folders in the platform's user data directory. Use `--agent-home <PATH>` to
override it. Catalog operations do not require a selected workspace; `agent
copy` does, and follows the normal `--workspace`, `--workspace-profile`, active
profile, or current-directory selection. `--all-workspaces` explicitly copies
to every registered workspace. Agent copy does not require `ws.toml`; it can
install into any existing project directory.

| Command | Description |
| --- | --- |
| `ws agent list [--json]` | List generated agents and imported references. |
| `ws agent generate <NAME> --industry <TEXT> --role <TEXT>` | Create a local, editable principal/global-market profile. Optional: `--seniority`, `--market`, `--description`, and `--from-source <REFERENCE-NAME>`. |
| `ws agent show <NAME>` | Print an agent profile or imported-reference provenance. |
| `ws agent edit <NAME> [--editor <EXECUTABLE>]` | Open the profile with `--editor`, `$VISUAL`, or `$EDITOR`. Use `--stdin` to replace it from standard input. |
| `ws agent validate <NAME>` | Check the profile metadata and prompt body. |
| `ws agent import <GITHUB-URL> [--name <NAME>] [--path <PATH>] [--ref <REF>]` | Sparse-check out a GitHub repository directory as preserved reference files. URLs may include `/tree/<ref>/<path>`. |
| `ws agent copy <NAME> [--target <TARGET>] [--to <PATH>]` | Install a rendered agent/rule/command/instructions file in the selected workspace. Defaults to `copilot`. |

Agent names are lowercase slugs. Generation is a deterministic local template,
not a hosted-model call. GitHub imports are reference material, are not
executed, and never overwrite an existing catalog entry. `--from-source` adds
Markdown from an imported reference to a new draft and marks it as untrusted;
review it before use.

Supported `--target` values and default workspace paths:

| Target | Default path | Semantics |
| --- | --- | --- |
| `portable` | `.agents/<name>.md` | Portable Markdown; manually use with AI tools. |
| `copilot` | `.github/agents/<name>.agent.md` | GitHub Copilot custom agent profile. |
| `claude` | `.claude/agents/<name>.md` | Claude Code subagent profile. |
| `cursor-rule` | `.cursor/rules/<name>.mdc` | Cursor project rule, not a delegated agent. |
| `gemini-command` | `.gemini/commands/<name>.toml` | Gemini CLI custom prompt command. |
| `codex-instructions` | `AGENTS.md` | Codex project instructions; applies as project guidance, not a subagent. |
| `windsurf-rule` | `.windsurf/rules/<name>.md` | Windsurf project rule, not a delegated agent. |
| `source` | Required `--to <PATH>` | Copy an imported reference directory without transforming it. |

For example, `ws -w ./platform agent copy principal-reviewer --target claude`
installs one Claude subagent. Existing files and directories are never
overwritten; the Codex `AGENTS.md` target therefore requires an empty destination
workspace or a manually chosen workflow to merge instructions.

## Workspace commands

Workspace commands load `<workspace-root>/ws.toml`. The manifest declares
target/project names, paths, build and start commands, infrastructure file
locations, profiles, and services. Infrastructure file paths are only
required for commands that use them.

| Command | Options | Description |
| --- | --- | --- |
| `ws workspace list` | `--json` | List configured targets/projects; optionally output JSON. |
| `ws workspace build [TARGET]` | `--runner <local\|skaffold>` (default `local`); `--project <PROJECT>` | Build configured project(s), or all Skaffold image artifacts. Local builds require a target; `all` builds every configured target. |
| `ws workspace start [TARGET]` | `--runner <local\|skaffold>` (default `local`); `--project <PROJECT>`; `--kube-context <CONTEXT>` | Start a local project, or run the Skaffold development pipeline. Skaffold mode requires a Kubernetes context and does not take a target or project. |

For local builds, a target with multiple projects builds each configured
project in sequence unless `--project` selects one. Local start runs in the
foreground; if a target has multiple startable projects, specify `--project`.
Build/start commands and project definitions come from `ws.toml`, not command
line arguments.

## Infrastructure commands

Infrastructure commands use the `[infra]` settings in `ws.toml`. The global
`--compose-file` and `--skaffold-file` options override their corresponding
manifest paths.

| Command | Options | Description |
| --- | --- | --- |
| `ws infra info` | — | Show workspace, Compose, Skaffold, chart, and Compose profile/service information. |
| `ws infra start` | `--runner <compose\|skaffold>` (default `compose`); repeatable `--profile <PROFILE>`; repeatable `--service <SERVICE>`; `--kube-context <CONTEXT>` | Start selected Compose services in the background, or run the Skaffold development pipeline. |
| `ws infra stop` | `--runner <compose\|skaffold>` (default `compose`); repeatable `--profile <PROFILE>`; repeatable `--service <SERVICE>`; `--kube-context <CONTEXT>`; `--confirm-delete` | Stop Compose services, or delete the Skaffold deployment. Skaffold mode requires both `--confirm-delete` and `--kube-context`. |
| `ws infra status` | `--runner <compose\|skaffold>` (default `compose`); repeatable `--profile <PROFILE>`; `--kube-context <CONTEXT>` | Show Compose service status, or Kubernetes pod status for the selected context. |

Compose profiles and their services are declared in `ws.toml`. If no profile is
specified, `infra.default_profiles` is used. `--profile` and `--service` apply
only to the Compose runner; Skaffold/Kubernetes operations require an explicit
context.

## Component commands

Components are named in `ws.toml` and can represent infrastructure, CI,
frontend, backend, API, or chart projects. The CLI does not guess a project's
language or package manager. Each action runs the exact argument vector
configured for that component, from its configured directory, without invoking
a shell.

| Command | Description |
| --- | --- |
| `ws component list` | List configured components, paths, and available actions. |
| `ws component list --json` | Print component information as JSON. |
| `ws component run <NAME> <ACTION>` | Run one configured action for a component. |
| `ws deploy <NAME>` | Shorthand for `ws component run <NAME> deploy`. |

Supported actions are `install`, `version`, `check`, `deps`, `lint`, `test`,
`build`, `upgrade`, and `deploy`. An action must be configured for the selected
component. For example, `ws component run backend lint` runs the backend's
configured lint command. `ws deploy infra` runs the `infra` component's
configured deploy action. Upgrade and deploy are explicit actions: the CLI
itself does not change dependency files or create cloud resources unless the
configured command does so. Action names in the manifest must match the
supported actions above.

Component commands can be run across all registered workspaces explicitly:

```sh
ws --all-workspaces component run backend test
ws --all-workspaces component run chart build
ws --all-workspaces deploy backend
```

### Component configuration example

Add component sections to the workspace manifest. Action values are command
and argument arrays; use separate array elements for arguments rather than
shell quoting or command chaining.

```toml
[workspace.components.infra]
path = "."
[workspace.components.infra.actions]
check = ["docker", "compose", "config", "--quiet"]
deploy = ["skaffold", "run", "--filename", "skaffold.yaml"]

[workspace.components.ci]
path = "."
[workspace.components.ci.actions]
check = ["cargo", "check", "--workspace"]
lint = ["cargo", "clippy", "--workspace", "--all-targets", "--all-features"]
test = ["cargo", "test", "--workspace"]

[workspace.components.frontend]
path = "apps/frontend"
[workspace.components.frontend.actions]
install = ["npm", "ci"]
version = ["npm", "--version"]
deps = ["npm", "audit"]
lint = ["npm", "run", "lint"]
test = ["npm", "test"]
build = ["npm", "run", "build"]
upgrade = ["npm", "update"]
deploy = ["npm", "run", "deploy"]

[workspace.components.backend]
path = "services/backend"
[workspace.components.backend.actions]
install = ["cargo", "fetch"]
version = ["cargo", "--version"]
check = ["cargo", "check"]
lint = ["cargo", "clippy", "--all-targets", "--all-features"]
test = ["cargo", "test"]
build = ["cargo", "build", "--release"]

[workspace.components.api]
path = "services/api"
[workspace.components.api.actions]
install = ["cargo", "fetch"]
check = ["cargo", "check", "--manifest-path", "Cargo.toml"]
test = ["cargo", "test", "--manifest-path", "Cargo.toml"]

[workspace.components.chart]
path = "charts/platform"
[workspace.components.chart.actions]
lint = ["helm", "lint", "."]
check = ["helm", "template", "platform", "."]
deploy = ["helm", "upgrade", "--install", "platform", "."]
```

Each selected workspace supplies its own component paths and action commands.
Configure only actions appropriate to the project; actions not present in
`ws.toml` fail with an explicit message. Use `ws component list` to inspect
what is configured.

## Modules and plugins

The module command family operates on both built-in modules and plugin modules:

| Command | Options / arguments | Description |
| --- | --- | --- |
| `ws module list` | `--enabled-only`; `--json` | List registered modules and their runtime profiles. |
| `ws module info <NAME>` | — | Show module/plugin metadata, state, requirements, and dependencies. |
| `ws module enable <NAME>` | — | Check prerequisites and memory budget, then enable the module. |
| `ws module disable <NAME>` | `--force` | Disable a module. `--force` overrides enabled downstream modules that depend on it. |
| `ws module deps <NAME>` | `--tree` | Show prerequisite modules, external tools, and schemas; `--tree` prints the dependency tree. |
| `ws module tune <NAME>` | required `--memory-mib <MIB>` and `--concurrency <COUNT>` | Set the module's memory estimate per worker and concurrency. Both values must be greater than zero. |
| `ws module validate` | `--strict` | Validate enabled modules and the total memory budget. Missing tools are warnings by default and errors in strict mode. |

The built-in module catalog is:

| Module | Declared prerequisites |
| --- | --- |
| `asset-discovery` | External tools: `nmap`, `katana`, `playwright`. |
| `risk-finding` | Module: `asset-discovery`. |
| `risk-prioritization` | Module: `risk-finding`. |

Plugin modules are additional names under `[modules.<name>]` in the module
configuration file. They use the same `ws module` commands; there are no
plugin-specific subcommands in the current CLI. Plugin metadata fields include
`version`, `description`, `required_tools`, `dependencies`, `schemas`, and
`default_memory_mib`. Their runtime state also includes `enabled`,
`memory_mib`, and `concurrency`.

The default module configuration file is:

| Platform | Default path |
| --- | --- |
| macOS | `$HOME/Library/Application Support/ws/config.toml` |
| Linux/other Unix | `$XDG_CONFIG_HOME/ws/config.toml`, or `$HOME/.config/ws/config.toml` if `XDG_CONFIG_HOME` is unset |
| Windows | `%APPDATA%/ws/config.toml` |

Pass `--config <PATH>` to use another module configuration file. This file is
separate from the workspace manifest.

## Workspace manifest example

The filename recognized by the current CLI is **`ws.toml`** in the workspace
root; `.ws.toml` is not auto-detected. Workspace and infrastructure definitions
must currently be stored in this manifest. Command-line options select the
workspace root or override the Compose/Skaffold paths; they cannot replace the
manifest's project, target, profile, or service definitions.

```toml
[workspace.targets]
frontend = [
  { name = "dashboard", path = "apps/dashboard", build = ["npm", "run", "build"], start = ["npm", "run", "dev"] },
]

[infra]
compose_file = "infra/compose.yaml"
skaffold_file = "skaffold.yaml"
chart_directory = "charts"
default_profiles = ["infra"]

[infra.compose_profiles]
infra = ["postgres", "redis"]
cloud-aws = ["localstack"]
```

Example workspace selection and path overrides:

```sh
ws --workspace ./platform workspace list
ws --workspace ./platform workspace build frontend --project dashboard
ws --workspace-profile dev workspace list
ws --all-workspaces workspace list
ws --workspace ./platform --compose-file ./compose.dev.yaml infra start --profile infra
ws --workspace ./platform --skaffold-file ./skaffold.dev.yaml infra start \
  --runner skaffold --kube-context minikube
```

## Plugin configuration example

This is a separate TOML file, selected with `--config` or stored at the
platform default path. Omitted runtime values use the CLI's defaults.

```toml
schema_version = 1

[modules.custom-audit]
enabled = false
memory_mib = 256
concurrency = 1
default_memory_mib = 256
version = "1.0.0"
description = "Custom audit worker"
required_tools = ["audit-tool"]
dependencies = ["asset-discovery"]
schemas = ["postgres: audit_results schema"]
```

`ws module enable custom-audit` requires its configured dependency to be
enabled, each required executable to be available on `PATH`, and its
`memory_mib × concurrency` estimate to fit within the global
`--max-memory-mib` budget. Enabled module estimates are summed for the budget
check; they are not runtime process limits.

## More help

```sh
ws --help
ws workspace --help
ws infra start --help
ws component run --help
ws module tune --help
ws info
```
