use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use pc_bridge_mcp::mcp::McpHandler;
use pc_bridge_mcp::server::build_router;
use pc_bridge_mcp::tools::{get_pc_specs, parse_nvidia_smi_csv, run_shell_command};
use serde_json::{json, Value};
use tower::ServiceExt;

#[test]
fn test_parse_nvidia_smi_csv_valid() {
    let sample = "NVIDIA GeForce RTX 4090, 42, 6144, 24576, 61\n";
    let status = parse_nvidia_smi_csv(sample).unwrap();
    assert_eq!(status.gpu_name, "NVIDIA GeForce RTX 4090");
    assert_eq!(status.gpu_utilization_percent, 42);
    assert_eq!(status.vram_used_mb, 6144);
    assert_eq!(status.vram_total_mb, 24576);
    assert_eq!(status.vram_usage_percent, 25.0);
    assert_eq!(status.temperature_c, 61);
}

#[test]
fn test_parse_nvidia_smi_csv_multi_gpu_uses_first() {
    let sample = "RTX 3080, 10, 1024, 10240, 45\nRTX 3060, 80, 8192, 12288, 70\n";
    let status = parse_nvidia_smi_csv(sample).unwrap();
    assert_eq!(status.gpu_name, "RTX 3080");
    assert_eq!(status.vram_usage_percent, 10.0);
}

#[test]
fn test_parse_nvidia_smi_csv_errors() {
    assert!(parse_nvidia_smi_csv("").is_err());
    assert!(parse_nvidia_smi_csv("bad,line").is_err());
    assert!(parse_nvidia_smi_csv("RTX, not_a_num, 100, 1000, 50").is_err());
}

#[test]
fn test_parse_nvidia_smi_csv_zero_vram_guard() {
    let status = parse_nvidia_smi_csv("Test GPU, 0, 0, 0, 30").unwrap();
    assert_eq!(status.vram_usage_percent, 0.0);
}

#[tokio::test]
async fn test_get_pc_specs_returns_valid_metrics() {
    let specs = get_pc_specs().await;
    assert!(!specs.hostname.is_empty());
    assert!(!specs.os.is_empty());
    assert!(specs.cpu_cores_logical >= 1);
    assert!(specs.ram_total_gb > 0.0);
    assert!(specs.disk_total_gb > 0.0);
}

#[tokio::test]
async fn test_run_shell_command_stdout_and_stderr() {
    let out = run_shell_command("echo hello-mcp", 10).await;
    assert!(out.contains("hello-mcp"), "unexpected stdout: {out}");

    #[cfg(windows)]
    let fail_cmd = "echo oops 1>&2 && exit /b 1";
    #[cfg(not(windows))]
    let fail_cmd = "echo oops >&2 && exit 1";

    let err_out = run_shell_command(fail_cmd, 10).await;
    assert!(err_out.contains("oops"), "unexpected stderr: {err_out}");
}

#[tokio::test]
async fn test_mcp_jsonrpc_lifecycle_and_tools() {
    let handler = McpHandler::default();

    // 1. initialize
    let init = handler
        .handle_raw_json(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
        .await
        .expect("initialize response");
    assert!(init.error.is_none());
    let init_res = init.result.unwrap();
    assert_eq!(init_res["serverInfo"]["name"], "Remote-PC-Bridge");

    // 2. notifications/initialized -> no response
    let notif = handler
        .handle_raw_json(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
        .await;
    assert!(notif.is_none());

    // 3. ping
    let ping = handler
        .handle_raw_json(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#)
        .await
        .unwrap();
    assert!(ping.error.is_none());

    // 4. tools/list
    let list = handler
        .handle_raw_json(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#)
        .await
        .unwrap();
    let tools = list.result.unwrap()["tools"].as_array().unwrap().clone();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["get_pc_specs", "get_gpu_status", "run_command"]);

    // 5. tools/call -> get_pc_specs
    let call_specs = handler
        .handle_raw_json(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_pc_specs","arguments":{}}}"#,
        )
        .await
        .unwrap();
    let text = call_specs.result.unwrap()["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert!(parsed["cpu_cores_logical"].as_u64().unwrap() >= 1);

    // 6. tools/call -> run_command
    let call_cmd = handler
        .handle_raw_json(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"run_command","arguments":{"command":"echo rust-ok"}}}"#,
        )
        .await
        .unwrap();
    let cmd_text = call_cmd.result.unwrap()["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(cmd_text.contains("rust-ok"));

    // 7. Error cases: unknown tool, missing arg, unknown method, invalid json
    let bad_tool = handler
        .handle_raw_json(
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
        )
        .await
        .unwrap();
    assert_eq!(bad_tool.error.unwrap().code, -32602);

    let missing_arg = handler
        .handle_raw_json(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"run_command","arguments":{}}}"#,
        )
        .await
        .unwrap();
    assert_eq!(missing_arg.error.unwrap().code, -32602);

    let bad_method = handler
        .handle_raw_json(r#"{"jsonrpc":"2.0","id":8,"method":"unknown/method"}"#)
        .await
        .unwrap();
    assert_eq!(bad_method.error.unwrap().code, -32601);

    let parse_err = handler.handle_raw_json("{not valid json").await.unwrap();
    assert_eq!(parse_err.error.unwrap().code, -32700);
}

#[tokio::test]
async fn test_http_health_and_streamable_mcp_endpoint() {
    let app = build_router(McpHandler::default());

    let health_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);

    let payload = json!({
        "jsonrpc": "2.0",
        "id": 99,
        "method": "tools/list"
    })
    .to_string();

    let mcp_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(payload))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mcp_resp.status(), StatusCode::OK);
    let body_bytes = mcp_resp.into_body().collect().await.unwrap().to_bytes();
    let body_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(body_json["id"], 99);
    assert_eq!(body_json["result"]["tools"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn test_sse_session_endpoint_and_message_delivery() {
    let app = build_router(McpHandler::default());

    // Open SSE stream
    let sse_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sse")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);

    let mut body = sse_resp.into_body();
    let first_frame = body.frame().await.unwrap().unwrap();
    let first_data = String::from_utf8(first_frame.into_data().unwrap().to_vec()).unwrap();
    assert!(first_data.contains("event: endpoint"), "frame: {first_data}");

    // Extract /messages/?session_id=...
    let endpoint_uri = first_data
        .lines()
        .find_map(|l| l.strip_prefix("data: "))
        .expect("endpoint data line")
        .trim()
        .to_string();

    // Post JSON-RPC ping to that session
    let post_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&endpoint_uri)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(post_resp.status(), StatusCode::ACCEPTED);

    // Receive response on SSE stream
    let second_frame = body.frame().await.unwrap().unwrap();
    let second_data = String::from_utf8(second_frame.into_data().unwrap().to_vec()).unwrap();
    assert!(second_data.contains("event: message"), "frame: {second_data}");
    assert!(second_data.contains(r#""id":7"#), "frame: {second_data}");
}
