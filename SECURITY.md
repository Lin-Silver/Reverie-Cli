# Security Policy

## Supported version

Security work targets current source on `main`. The current Rust version is `3.0.0-dev`; Python 2.5.5 is a frozen compatibility baseline. Reverie runs tools under the current user's account and is not an operating-system sandbox.

## Reporting a vulnerability

Do not include credentials, personal data or an unpatched exploit in a public issue. Contact the maintainer at `raiden@reverie.dev` with the affected source/version, impact, reproduction and suggested remediation. This is the repository's published contact; a response deadline is not guaranteed here.

## Runtime boundary

Rust distinguishes capability levels, approval modes, subsystem trust, execution scope and command/path checks. An absent permission level is currently interpreted as `full_control`; normal approval mode still requests approval for terminal commands. `strict`, `auto` and `full_access` have different approval behavior. Consult [the current permission guide](docs/SECURITY_PERMISSIONS.md) and the actual tool request before execution. Historical Python defaults and blanket command/deletion restrictions are not universal Rust guarantees.

Allowed commands and third-party tools can access resources available to the current account. Workspace path checks, review and recovery reduce specific risks; they do not prove arbitrary executables harmless. Native desktop access, browser upload, MCP/plugin trust and persistent grants have additional checks that require their own source-bound validation.

Supply provider credentials through supported environment/profile mechanisms, and keep `.reverie`, `.env`, API keys, browser profiles and private audit records out of publication. See [storage and backup](docs/CONFIGURATION.md) and [vulnerability policy details](docs/SECURITY_PERMISSIONS.md).
