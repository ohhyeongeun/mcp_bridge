# Security Policy

## Operational Security Notes

- **Default Localhost Binding**: `pc_bridge_mcp.py` binds to `127.0.0.1:8000` by default. Expose remotely only over an authenticated private overlay such as Tailscale or SSH tunneling.
- **Opt-In Command Execution**: `run_command` is disabled by default (`MCP_BRIDGE_ALLOW_SHELL=0`). Enable it only in trusted environments and restrict executables with `MCP_BRIDGE_ALLOWED_COMMANDS`.
