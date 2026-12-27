use serde::{Deserialize, Serialize};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use sysinfo::{Disks, System};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PcSpecs {
    pub hostname: String,
    pub os: String,
    pub cpu_cores_logical: usize,
    pub cpu_usage_percent: f64,
    pub ram_total_gb: f64,
    pub ram_available_gb: f64,
    pub disk_total_gb: f64,
    pub disk_free_gb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GpuStatus {
    pub gpu_name: String,
    pub gpu_utilization_percent: u32,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,
    pub vram_usage_percent: f64,
    pub temperature_c: i32,
}

fn round2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

fn round1(val: f64) -> f64 {
    (val * 10.0).round() / 10.0
}

/// Collect OS, CPU, RAM, and primary disk metrics natively via `sysinfo` (zero subprocesses).
pub fn get_pc_specs_sync() -> PcSpecs {
    let mut sys = System::new_all();
    sys.refresh_cpu_usage();
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    sys.refresh_cpu_usage();
    sys.refresh_memory();

    let hostname = System::host_name().unwrap_or_default();
    let os_name = System::name().unwrap_or_else(|| std::env::consts::OS.to_string());
    let os_ver = System::os_version().unwrap_or_default();
    let os = format!("{os_name} {os_ver}").trim().to_string();

    let cpu_cores_logical = sys.cpus().len();
    let cpu_usage_percent = round1(sys.global_cpu_usage() as f64);

    let gib = (1024u64 * 1024 * 1024) as f64;
    let ram_total_gb = round2(sys.total_memory() as f64 / gib);
    let ram_available_gb = round2(sys.available_memory() as f64 / gib);

    let disks = Disks::new_with_refreshed_list();
    let primary_disk = disks
        .iter()
        .find(|d| {
            let mp = d.mount_point().to_string_lossy();
            #[cfg(windows)]
            {
                mp.eq_ignore_ascii_case("C:\\") || mp.eq_ignore_ascii_case("C:/")
            }
            #[cfg(not(windows))]
            {
                mp == "/"
            }
        })
        .or_else(|| disks.iter().next());

    let (disk_total_gb, disk_free_gb) = match primary_disk {
        Some(d) => (
            round2(d.total_space() as f64 / gib),
            round2(d.available_space() as f64 / gib),
        ),
        None => (0.0, 0.0),
    };

    PcSpecs {
        hostname,
        os,
        cpu_cores_logical,
        cpu_usage_percent,
        ram_total_gb,
        ram_available_gb,
        disk_total_gb,
        disk_free_gb,
    }
}

pub async fn get_pc_specs() -> PcSpecs {
    tokio::task::spawn_blocking(get_pc_specs_sync)
        .await
        .unwrap_or_else(|_| get_pc_specs_sync())
}

/// Parse the CSV output of:
/// `nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu --format=csv,noheader,nounits`
pub fn parse_nvidia_smi_csv(stdout: &str) -> Result<GpuStatus, String> {
    let line = stdout
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .ok_or_else(|| "nvidia-smi 출력이 비어 있습니다.".to_string())?;

    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    if parts.len() < 5 {
        return Err(format!("예상치 못한 nvidia-smi 출력 형식: {line}"));
    }

    let gpu_name = parts[0].to_string();
    let gpu_utilization_percent = parts[1]
        .parse::<u32>()
        .map_err(|e| format!("GPU 사용률 파싱 실패: {e}"))?;
    let vram_used_mb = parts[2]
        .parse::<u32>()
        .map_err(|e| format!("VRAM 사용량 파싱 실패: {e}"))?;
    let vram_total_mb = parts[3]
        .parse::<u32>()
        .map_err(|e| format!("VRAM 전체 용량 파싱 실패: {e}"))?;
    let temperature_c = parts[4]
        .parse::<i32>()
        .map_err(|e| format!("GPU 온도 파싱 실패: {e}"))?;

    let vram_usage_percent = if vram_total_mb > 0 {
        round1((vram_used_mb as f64 / vram_total_mb as f64) * 100.0)
    } else {
        0.0
    };

    Ok(GpuStatus {
        gpu_name,
        gpu_utilization_percent,
        vram_used_mb,
        vram_total_mb,
        vram_usage_percent,
        temperature_c,
    })
}

struct CommandOutcome {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_with_timeout_sync(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<CommandOutcome, CommandRunError> {
    let mut child = Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                CommandRunError::NotFound
            } else {
                CommandRunError::Io(e.to_string())
            }
        })?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = stdout_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = stderr_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(CommandRunError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(CommandRunError::Io(e.to_string())),
        }
    };

    let stdout_bytes = stdout_thread.join().unwrap_or_default();
    let stderr_bytes = stderr_thread.join().unwrap_or_default();

    Ok(CommandOutcome {
        success: status.success(),
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
    })
}

enum CommandRunError {
    NotFound,
    Timeout,
    Io(String),
}

pub async fn get_gpu_status() -> serde_json::Value {
    let res = tokio::task::spawn_blocking(|| {
        run_with_timeout_sync(
            "nvidia-smi",
            &[
                "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
                "--format=csv,noheader,nounits",
            ],
            Duration::from_secs(10),
        )
    })
    .await;

    let output = match res {
        Ok(Ok(out)) => out,
        Ok(Err(CommandRunError::NotFound)) => {
            return serde_json::json!({
                "error": "nvidia-smi를 찾을 수 없습니다. NVIDIA 드라이버 설치 상태를 확인하세요."
            });
        }
        Ok(Err(CommandRunError::Timeout)) => {
            return serde_json::json!({
                "error": "GPU 조회 오류: nvidia-smi 실행 시간이 초과되었습니다 (10s)."
            });
        }
        Ok(Err(CommandRunError::Io(e))) => {
            return serde_json::json!({
                "error": format!("GPU 조회 오류: {e}")
            });
        }
        Err(e) => {
            return serde_json::json!({
                "error": format!("GPU 조회 오류: {e}")
            });
        }
    };

    if !output.success {
        let stderr = output.stderr.trim().to_string();
        return serde_json::json!({
            "error": if stderr.is_empty() { "nvidia-smi 실행 실패".to_string() } else { stderr }
        });
    }

    match parse_nvidia_smi_csv(&output.stdout) {
        Ok(status) => serde_json::to_value(status).unwrap_or_else(|e| {
            serde_json::json!({ "error": format!("GPU 조회 오류: {e}") })
        }),
        Err(e) => serde_json::json!({ "error": format!("GPU 조회 오류: {e}") }),
    }
}

/// Execute a shell command with a timeout (matching `pc_bridge_mcp.py` semantics).
pub async fn run_shell_command(command: &str, timeout_secs: u64) -> String {
    let cmd_str = command.to_string();
    let res = tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        let outcome = run_with_timeout_sync("cmd", &["/C", &cmd_str], Duration::from_secs(timeout_secs));
        #[cfg(not(windows))]
        let outcome = run_with_timeout_sync("sh", &["-c", &cmd_str], Duration::from_secs(timeout_secs));
        outcome
    })
    .await;

    match res {
        Ok(Ok(out)) => {
            if out.success {
                out.stdout
            } else {
                out.stderr
            }
        }
        Ok(Err(CommandRunError::Timeout)) => {
            format!("실행 오류: 명령 실행 시간이 초과되었습니다 ({timeout_secs}s).")
        }
        Ok(Err(CommandRunError::NotFound)) => "실행 오류: 쉘을 찾을 수 없습니다.".to_string(),
        Ok(Err(CommandRunError::Io(e))) => format!("실행 오류: {e}"),
        Err(e) => format!("실행 오류: {e}"),
    }
}
