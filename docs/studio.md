# EKOS Studio

EKOS Studio is EKOS and its modules as one product: Sources, Capture, Lakehouse, Flow, Govern and BI. Superset is
served inside the console at `/bi/`, signed in with the console's sign-in (RFC 0319, RFC 0320).

## The set

A Studio **set** names the exact version of every component, and the binary is built with one set
(`ekos/crates/cli/studio/studio-set.toml`):

| Component | Modules | Pinned by |
| --- | --- | --- |
| `ekos` | sources, govern | binary checksum; image digest |
| `ekos-lakehouse` | lakehouse, flow | binary checksum |
| `ekos-cdc` | capture | binary checksum |
| `superset` | bi | image digest |
| `postgres` | (compose and Kubernetes) | image digest |

A set is published only after the end-to-end run passes on it. Until then it is a **candidate**, and
`ekos studio doctor` says which components are not pinned yet. The current set is `2026.12-rc1`, a candidate.

A binary is pinned by one checksum per release target, the checksum of the program itself:

```toml
[components.ekos.sha256_targets]
x86_64-unknown-linux-gnu = "6410a772…"
aarch64-apple-darwin = "3f1f32eb…"
```

`ekos studio doctor` compares the running program with the entry for its own target. The set built into a binary
never pins that binary or its image (a program cannot hold its own checksum), so a published set comes as a file
with the release and is given with `--set`:

```bash
scripts/studio-set-checksums.sh alexeyban/EKOS v1.9.0 ekos   # the table, from a published release
ekos studio init --set studio-set.toml
```

Not published yet: ekos-cdc has no release, and the set needs the next ekos-lakehouse release.

## One machine (a laptop or a server)

```bash
ekos studio init          # every module of the set; --modules, --profile native|trino, --target laptop|server
ekos studio doctor        # before: set, ports, memory, disk, docker, the image digest, secrets, cookies
ekos studio up            # the console; Superset as a loopback container, initialised once
ekos studio status        # per module: component, version, healthy, why not
ekos studio down          # the console when no run is in progress, then Superset
```

- **Where things live.** `init` writes `<home>/control/studio/`:
  - `studio.toml` and a copy of the set;
  - `superset_config.py`, yours to edit;
  - `secrets/`: one file per secret, readable by you only.

  It also sets the console's `bi_url`, and on a laptop local sign-in.
- **Without Docker,** `up` starts the console, and the BI module reports that Superset does not answer. That is
  Studio without BI, a valid install.
- **The desktop app** (EKOS.DEV) runs `ekos studio up` when the home is a Studio install, and `ekos studio down` on
  quit.

### Measured on a laptop (native profile, idle)

| What | Measured |
| --- | --- |
| Cold start: new Superset container, metadata created, roles initialised, console | 36 s |
| Warm start: existing container, console | 7.8 s |
| Console, idle (supervisor and the API), resident memory | 141 MiB |
| Superset, idle | 235 MiB (limit 2 GiB) |
| Superset image on disk | 922 MiB |
| Superset metadata volume, new | 0.7 MB |
| `ekos-lakehouse` binary | 157 MiB |

Measured on 2026-12-24 on one Linux machine (Ubuntu 24.04, x86_64, 47 GiB free memory). Not measured yet: memory
during a pipeline run, the Trino profile, macOS and Windows.

## A server: compose

`ekos studio init --target server` writes `control/studio/compose.yaml`, the same file as
`deploy/studio/compose.yaml`:

- **What runs:** the console, Superset and one PostgreSQL. The database has schema `superset` for Superset's metadata
  and `flow` for ekos-flow's state; the console's own database stays SQLite in its volume.
- **What is reachable:** only the console is published, on loopback. Put a TLS proxy in front.
- **Configuration:** sign-in settings go in `.env` beside the compose file.
- **Starting:** `ekos studio up` runs `docker compose up -d --wait`.

## A cluster: Helm

`ekos studio init --target kubernetes` writes `values-studio.yaml`. Then:

```bash
kubectl create secret generic ekos-studio --from-file=<home>/control/studio/secrets/
helm install ekos deploy/helm/ekos -f <home>/control/studio/values-studio.yaml
```

- **Reachability:** Superset and PostgreSQL get ClusterIP Services only; the console reaches Superset inside the
  cluster.
- **Azure:** the Terraform module (`deploy/terraform/modules/azure`) installs the same chart with `studio = true` and
  generates the secrets itself (Kubernetes only for now).

## Keeping and moving an install

```bash
ekos studio backup                          # <home>/backups/studio-<time>/
ekos studio restore <home>/backups/studio-…  # checked against its checksums first
ekos studio upgrade --to <set.toml>          # default: the set this binary carries
ekos studio upgrade --rehearse-rollback      # the same, failing the smoke test on purpose
```

- **A backup** holds:
  - the home, with every project, the console's database and its run logs;
  - the install, with its secrets;
  - Superset's metadata;
  - a checksum for each file.
- **An upgrade** runs in a fixed order and stops at the first failure:
  1. the new set must name this one as an earlier set;
  2. back up;
  3. stop the console, after its runs, then Superset;
  4. switch the install to the new set;
  5. migrate each store in the set's order;
  6. start every module and check it is healthy.

  If anything fails, the backup is restored and the old set started again, and the command says so.

## Why Superset is safe behind the console

- **Superset trusts the console's identity only with a shared secret,** and only through the console: it listens on
  loopback or on a private network. `doctor` fails an install where Superset answers on another address, or where
  the compose file publishes it.
- **An API token never gets a Superset session.** Agents reach Superset's tools through the console's MCP gateway.
- **Policies are enforced at the SQL endpoint for every client** (RFC 0318). Superset reads the endpoint as the
  signed-in person's role.
