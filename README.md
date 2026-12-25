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

## CLI overview

```sh
ws info
ws help
ws <command> help
ws <command> <subcommand> --help
```

`ws info` prints the CLI usage, global options, command list, and nested
workspace, infrastructure, and module help in one view.

## Monorepo workspace

Workspace commands load `ws.toml` from the directory passed to `--workspace`
(or the current directory). Project paths and commands are declared in that
manifest and executed directly without a shell. The WeenSpace monorepo manifest
is at the workspace root and configures the frontend, backend, chart, CLI, and
mobile targets. Skaffold operates on the artifacts and Helm releases defined in
the configured `skaffold.yaml`; local-only CLI and mobile targets use their
configured local build commands.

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
