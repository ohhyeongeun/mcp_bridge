use clap::{Parser, ValueEnum};
use pc_bridge_mcp::mcp::McpHandler;
use pc_bridge_mcp::server::{build_router, run_stdio};
use std::process::ExitCode;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Transport {
    Sse,
    Stdio,
}

#[derive(Debug, Parser)]
#[command(
    name = "pc-bridge-mcp",
    version,
    about = "Remote-PC-Bridge MCP server (SSE/HTTP and stdio) for PC specs, NVIDIA GPU status, and shell commands"
)]
struct Cli {
    /// Transport mode: sse (default, matching pc_bridge_mcp.py) or stdio
    #[arg(long, value_enum, default_value_t = Transport::Sse, env = "MCP_TRANSPORT")]
    transport: Transport,

    /// Bind host for SSE/HTTP mode
    #[arg(long, default_value = "0.0.0.0", env = "MCP_HOST")]
    host: String,

    /// Bind port for SSE/HTTP mode
    #[arg(long, default_value_t = 8000, env = "MCP_PORT")]
    port: u16,

    /// Timeout in seconds for run_command tool
    #[arg(long, default_value_t = 30, env = "MCP_COMMAND_TIMEOUT")]
    command_timeout: u64,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let handler = McpHandler::new(cli.command_timeout);

    match cli.transport {
        Transport::Stdio => {
            if let Err(e) = run_stdio(handler).await {
                eprintln!("stdio error: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Transport::Sse => {
            let addr = format!("{}:{}", cli.host, cli.port);
            let listener = match tokio::net::TcpListener::bind(&addr).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("Failed to bind {addr}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            eprintln!("Remote-PC-Bridge MCP server listening on http://{addr} (SSE: /sse, HTTP: /mcp)");
            let app = build_router(handler);
            if let Err(e) = axum::serve(listener, app).await {
                eprintln!("server error: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
    }
}
