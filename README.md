# `ws`

`ws` is a cross-platform Rust CLI for monorepo project workflows, local
infrastructure, and worker-module preflight. Workspace actions run only the
commands explicitly configured in `ws.toml`; module metadata checks do not
execute external discovery tools. Memory values are configuration estimates,
not runtime process limits.

## Build

```sh
cargo build --release
```

Builds and tests run on Linux, macOS, and Windows with the latest stable Rust
toolchain via the GitHub Actions matrix.

## Install prebuilt releases

After a tag matching the Cargo package version (`v*`) is pushed, GitHub Actions
builds and publishes checksum-verified archives for Linux (x64/ARM64), macOS
(Intel/Apple silicon), and Windows (x64/ARM64). Installers download the
matching release binary; they do not require Rust or Cargo on the target
machine. Linux binaries target glibc and do not currently support Alpine/musl.

Linux and macOS:

```sh
curl -fsSL https://weenspace.github.io/weenspace-cli/install.sh | sh
```

Windows PowerShell (download the script first so it can be inspected):

```powershell
$installer = Join-Path $env:TEMP 'ws-install.ps1'
Invoke-WebRequest 'https://weenspace.github.io/weenspace-cli/install.ps1' -OutFile $installer
& $installer
Remove-Item $installer
```

Pin a release from the shell with
`curl -fsSL https://weenspace.github.io/weenspace-cli/install.sh | sh -s -- --version v1.2.3`,
or pass `-Version v1.2.3` to the PowerShell installer. The shell installer
installs to `~/.local/bin` by default; PowerShell installs under
`%LOCALAPPDATA%\Programs\ws` and adds that directory to the user PATH. Open a
new terminal after installation. Both installers create
`~/.ws/.ws.toml` (or `%USERPROFILE%\.ws\.ws.toml`) from the workspace starter
template if it does not already exist. `ws init` uses that template when
creating a project's `ws.toml`; it preserves existing edits. Workspace
profiles and module settings remain in the platform's user config file.

To enable the hosted installer page, set **Settings → Pages → Build and
deployment → Source** to **GitHub Actions** once. The Pages workflow then
publishes `site/` at
[`https://weenspace.github.io/weenspace-cli/`](https://weenspace.github.io/weenspace-cli/).
Create and push a `v*` tag to publish release archives; see
[`.github/workflows/release.yml`](.github/workflows/release.yml).
Installer sources: [`site/install.sh`](site/install.sh) and
[`site/install.ps1`](site/install.ps1).

## CLI overview

```sh
ws info
ws help
ws <command> help
ws <command> <subcommand> --help
```

`ws info` prints the CLI usage, global options, command list, and nested
configuration, agent, workspace, infrastructure, component, and module help
in one view.
See [COMMANDS.md](COMMANDS.md) for the complete command and configuration
reference.

## Component workflows

Configure install, dependency checks, lint, tests, builds, upgrades, and deploys
for infrastructure, CI, API, frontend, backend, or chart components in
`ws.toml`. Commands are explicit argument arrays and run directly without a
shell:

```sh
ws component list
ws component run backend lint
ws component run frontend upgrade
ws deploy backend
ws --all-workspaces component run chart build
```

Initialize a workspace with `ws init`, register it with
`ws config profile add dev ./workspace`, and choose it with
`ws config profile use dev`. Commands target only that active workspace by
default; `-w` or `--workspace-profile` selects a one-off workspace. Use
`--all-workspaces` when a command should run across every registered profile.
Batch runs are sequential and continue after failures. Each workspace configures
its own component actions.

## Agent catalog

Create portable Markdown agent profiles in a local catalog, then install them
into a selected workspace in the format that workspace's AI tool supports:

```sh
ws agent generate principal-reviewer \
  --industry software --role "security reviewer"
ws agent list
ws agent validate principal-reviewer
ws agent edit principal-reviewer
ws -w ./platform agent copy principal-reviewer --target copilot
```

Import a GitHub directory as reference material, then optionally generate an
editable agent draft that includes its Markdown files:

```sh
ws agent import \
  https://github.com/n8n-io/n8n/tree/master/.agents/review-rules
ws agent show review-rules
ws agent generate principal-reviewer --industry software \
  --role "security reviewer" --from-source review-rules
```

Imports are preserved as reference files and are never executed. Treat external
instructions as untrusted and review generated drafts before installing them.
The catalog is stored in the platform's user data directory; `--agent-home`
selects another location. Agent generation is local and deterministic and does
not call a hosted model API. Supported exports include Copilot and Claude agent
profiles, plus clearly distinguished Cursor/Windsurf rules, Gemini commands,
Codex project instructions, and portable Markdown. These adapters do not make
rules or prompt commands behave like delegated agents.

## Monorepo workspace

Workspace commands load `ws.toml` from the selected workspace: `--workspace`,
`--workspace-profile`, the active profile, or the current directory. Project
paths and commands are declared in that manifest and executed directly without
a shell. The WeenSpace monorepo manifest is at the workspace root and configures
the frontend, backend, chart, CLI, and mobile targets. Skaffold operates on the
artifacts and Helm releases defined in the configured `skaffold.yaml`;
local-only CLI and mobile targets use their configured local build commands.

```sh
ws --workspace /path/to/weenspace-platform workspace list
ws --workspace /path/to/weenspace-platform workspace build frontend
ws --workspace /path/to/weenspace-platform workspace build chart
ws --workspace /path/to/weenspace-platform workspace build cli
ws --workspace /path/to/weenspace-platform workspace build mobile
ws --workspace /path/to/weenspace-platform workspace build backend
ws --workspace /path/to/weenspace-platform workspace build --runner skaffold
ws --workspace /path/to/weenspace-platform workspace start frontend --project dashboard
ws --workspace /path/to/weenspace-platform workspace start --runner skaffold --kube-context minikube
```

Local builds execute each configured project command sequentially; `--project`
selects one project. Local `start` runs one project in the foreground. Targets
with multiple startable projects require `--project`. Skaffold builds all image
artifacts or runs the configured `dev` pipeline; `start --runner skaffold`
requires an explicit Kubernetes context.

## Infrastructure

The manifest declares Docker Compose profiles/services and paths to the Compose
file, Skaffold file, and Helm chart directory. `ws infra info` displays those
paths. Compose is the default runner and starts/stops services without deleting
volumes:

```sh
ws --workspace /path/to/weenspace-platform infra info
ws --workspace /path/to/weenspace-platform infra start
ws --workspace /path/to/weenspace-platform infra start --profile cloud-aws
ws --workspace /path/to/weenspace-platform infra start --profile infra --service postgres
ws --workspace /path/to/weenspace-platform infra status
ws --workspace /path/to/weenspace-platform infra stop
```

`ws infra start --runner skaffold --kube-context <context>` runs the Skaffold
dev pipeline, including configured Helm releases. Stopping that deployment
deletes Kubernetes resources and therefore requires both
`--confirm-delete` and `--kube-context`. Helm charts can also be linted locally
with `ws workspace build chart`.

## Module commands

```sh
ws module list [--enabled-only] [--json]
ws module info <name>
ws module enable <name> [--max-memory-mib <mib>]
ws module disable <name> [--force]
ws module deps <name> [--tree]
ws module tune <name> --memory-mib <mib> --concurrency <count> [--max-memory-mib <mib>]
ws module validate [--strict] [--max-memory-mib <mib>]
```

The default global memory budget is 1024 MiB. The budget check sums
`memory_mib × concurrency` for enabled modules; tuning and enabling fail if
they would exceed it. `validate` reports missing tools as warnings unless
`--strict` is supplied. Dependency and tool preflight checks use module
metadata and PATH lookup only; they do not connect to Redis/Postgres, execute
tools, run scans, or enforce worker memory limits.

Built-in metadata currently includes:

* `asset-discovery` — declares `nmap`, `katana`, and `playwright` as external
  requirements.
* `risk-finding` — depends on `asset-discovery`.
* `risk-prioritization` — depends on `risk-finding`.

The config file is stored in the platform's standard per-user config directory.
Use `--config <path>` to select a different TOML file. Configured module names
not in the built-in catalog are shown as plugins; plugin metadata can be stored
alongside the module state in that TOML file. `--json` output and conventional
exit codes make list and preflight operations suitable for worker wrappers such
as Celery, Airflow, or n8n.

Plugin module state may include `version`, `description`, `required_tools`,
`dependencies`, `schemas`, and `default_memory_mib` fields.
