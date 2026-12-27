# pc-bridge-mcp (Rust)

High-performance Rust port of `pc_bridge_mcp.py` (`Remote-PC-Bridge` MCP JSON-RPC 2.0 server).

## Features
- **Zero-subprocess system metrics**: Uses `sysinfo` natively for `get_pc_specs` (hostname, OS, logical CPU cores, CPU %, RAM total/available GB, primary disk total/free GB).
- **NVIDIA GPU monitoring**: `get_gpu_status` parses `nvidia-smi` CSV output with a 10s timeout and structured error reporting.
- **Shell command execution**: `run_command` executes shell commands with a configurable timeout (default 30s) and `kill_on_drop`.
- **Dual MCP transports**:
  - **SSE + Streamable HTTP** (default `0.0.0.0:8000`, matching `pc_bridge_mcp.py`: `GET /sse`, `POST /messages/?session_id=...`, `POST /mcp`, `GET /health`)
  - **stdio** (`--transport stdio`) for local MCP clients.

## Build & Test

```bash
cargo test
cargo build --release
```

## Usage

```bash
# Default SSE server on 0.0.0.0:8000
./target/release/pc-bridge-mcp

# Custom host/port
./target/release/pc-bridge-mcp --host 127.0.0.1 --port 8080

# Stdio transport
./target/release/pc-bridge-mcp --transport stdio
```

> [!WARNING]
> `run_command` executes arbitrary shell commands and binds `0.0.0.0:8000` by default.
> Only expose on trusted networks (Tailscale, local LAN, or firewall-restricted hosts).
