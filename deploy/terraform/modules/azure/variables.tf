# ── where and how ─────────────────────────────────────────────────────────────

variable "name" {
  description = "Prefix of every resource name."
  type        = string
  default     = "ekos"
  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{1,14}$", var.name))
    error_message = "name: 2-15 lowercase letters, digits or dashes, starting with a letter."
  }
}

variable "location" {
  description = "Azure region, e.g. westeurope."
  type        = string
}

variable "resource_group_name" {
  description = "Resource group to create. Default: <name>-rg."
  type        = string
  default     = ""
}

variable "compute" {
  description = "Where EKOS runs: `vm` (one VM, Docker, a managed data disk), `container` (Azure Container Apps over Azure Files NFS) or `kubernetes` (AKS + the Helm chart)."
  type        = string
  default     = "vm"
  validation {
    condition     = contains(["vm", "container", "kubernetes"], var.compute)
    error_message = "compute must be vm, container or kubernetes."
  }
}

variable "exposure" {
  description = "`public` (default): the console is reachable from the internet. `private`: only from inside the network — Container Apps' internal environment with a private DNS zone in the VNet; on AKS the module adds no ingress, so give an internal one in helm_values. Not for `vm`: a VM without a public address needs your own way in."
  type        = string
  default     = "public"
  validation {
    condition     = contains(["public", "private"], var.exposure)
    error_message = "exposure must be public or private."
  }
  validation {
    condition     = var.exposure == "public" || var.compute != "vm"
    error_message = "exposure = \"private\" is for compute = container or kubernetes; a VM without a public address needs your own way in (a VPN, a bastion)."
  }
}

variable "image" {
  description = "The EKOS image."
  type        = string
  default     = "ghcr.io/alexeyban/ekos:1.1.0"
}

variable "acr_id" {
  description = "Resource id of an Azure Container Registry holding `image` (a private registry). The deployment's identity (and AKS's kubelet) gets AcrPull on it; the VM signs in with that identity at each start, Container Apps through its registry identity. Empty: the image is pulled anonymously."
  type        = string
  default     = ""
}

variable "domain" {
  description = "Public DNS name for the console. VM: optional (default: the public IP's <label>.<region>.cloudapp.azure.com; Caddy gets a certificate). Container: informational only, the app's own HTTPS name is used. Kubernetes: the ingress host, empty for port-forward only."
  type        = string
  default     = ""
}

variable "address_space" {
  type    = string
  default = "10.42.0.0/16"
}

variable "tags" {
  type    = map(string)
  default = {}
}

# ── the console ──────────────────────────────────────────────────────────────

variable "oidc" {
  description = "OIDC sign-in (Entra ID: issuer https://login.microsoftonline.com/<tenant>/v2.0). Empty issuer: generated static tokens, for a trial."
  type = object({
    issuer       = optional(string, "")
    client_id    = optional(string, "")
    scopes       = optional(string, "openid email profile groups")
    role_claim   = optional(string, "groups")
    write_values = optional(string, "")
  })
  default = {}
}

variable "oidc_client_secret" {
  type      = string
  default   = ""
  sensitive = true
}

variable "owners" {
  description = "Platform owners, comma-separated. With an OIDC issuer this turns production mode on."
  type        = string
  default     = ""
}

variable "env" {
  description = "More plain console settings (EKOS_CONSOLE_*, OLLAMA_HOST, …)."
  type        = map(string)
  default     = {}
}

variable "secrets" {
  description = "Secret console settings (model API keys, database passwords): variable name → value. Stored in Key Vault, injected from there."
  type        = map(string)
  default     = {}
  sensitive   = true
}

variable "external_secrets" {
  description = <<-EOT
    Secrets a person adds to this deployment's Key Vault themselves (the portal, or
    `az keyvault secret set`), so the value never enters Terraform or its state: console variable
    name → Key Vault secret name. The app reads them through its managed identity, which already
    holds "Key Vault Secrets User". The secret must exist before the apply that names it: a
    revision whose secret reference cannot be resolved does not start.
  EOT
  type        = map(string)
  default     = {}

  validation {
    condition     = alltrue([for k in keys(var.external_secrets) : can(regex("^[A-Z][A-Z0-9_]{0,63}$", k))])
    error_message = "external_secrets keys are environment variable names: capital letters, digits and _."
  }
  validation {
    condition     = alltrue([for v in values(var.external_secrets) : can(regex("^[A-Za-z0-9-]{1,127}$", v))])
    error_message = "external_secrets values are Key Vault secret names: letters, digits and - (1-127)."
  }
}

# ── sources ──────────────────────────────────────────────────────────────────

variable "git_repos" {
  description = "Repositories the git sync keeps under /sources: `name=https-url[#branch]`."
  type        = list(string)
  default     = []
}

variable "git_token" {
  description = "Access token for the repositories (stored in Key Vault)."
  type        = string
  default     = ""
  sensitive   = true
}

variable "git_username" {
  type    = string
  default = "x-access-token"
}

variable "git_sync_interval" {
  type    = number
  default = 300
}

# ── backups ──────────────────────────────────────────────────────────────────

variable "backup_cron" {
  description = "When the console backs the home up to Blob Storage (crontab, UTC). Empty: no scheduled backups."
  type        = string
  default     = "17 2 * * *"
}

variable "backup_retention_days" {
  type    = number
  default = 30
}

# ── sizes ────────────────────────────────────────────────────────────────────

variable "home_size_gb" {
  description = "The EKOS home (ledgers, console database) plus checked-out sources. On a VM a premium disk's size sets its IOPS: 32 GiB is a P4 (120 IOPS), too slow for a commit (a 142k-object one stalled at 46 % I/O pressure); keep 128 (P10, 500) or more."
  type        = number
  default     = 128
}

variable "vm_size" {
  type    = string
  default = "Standard_D4s_v5"
}

variable "ssh_public_key" {
  description = "VM only: the admin user's SSH public key (required by Azure)."
  type        = string
  default     = ""
}

variable "admin_cidrs" {
  description = "VM only: addresses allowed to SSH in. Empty: no SSH from the internet."
  type        = list(string)
  default     = []
}

variable "allowed_cidrs" {
  description = "VM and Container Apps: addresses allowed to reach the console over HTTPS (0.0.0.0/0 = anyone)."
  type        = list(string)
  default     = ["0.0.0.0/0"]
}

variable "container_cpu" {
  type    = number
  default = 2
}

variable "container_memory" {
  description = "Container Apps memory, e.g. 4Gi (Consumption: 2 GiB per vCPU)."
  type        = string
  default     = "4Gi"
}

variable "aks_node_size" {
  type    = string
  default = "Standard_D4s_v5"
}

variable "kubernetes_namespace" {
  type    = string
  default = "ekos"
}

variable "helm_values" {
  description = "Kubernetes only: extra values files (YAML strings) for the chart. With a domain, give the ingress class and TLS here."
  type        = list(string)
  default     = []
}

variable "studio" {
  description = "EKOS Studio (RFC 0320 §4.7): Superset under the console's /bi/ and one PostgreSQL, from the set's generated Helm values (deploy/studio/values-studio.yaml). Kubernetes only for now."
  type        = bool
  default     = false
  validation {
    condition     = !var.studio || var.compute == "kubernetes"
    error_message = "studio = true needs compute = \"kubernetes\" (the chart's Studio part); the VM and Container Apps forms of the Studio set are not built yet."
  }
}
