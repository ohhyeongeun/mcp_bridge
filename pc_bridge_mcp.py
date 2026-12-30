"""Lightweight FastMCP server for PC telemetry and opt-in guarded command execution."""

from __future__ import annotations

import os
import platform
import shlex
import subprocess
from typing import Any

import psutil
from fastmcp import FastMCP

mcp = FastMCP("Remote-PC-Bridge")


def _default_disk_path() -> str:
    return "C:\\" if platform.system() == "Windows" else "/"


def _is_shell_enabled() -> bool:
    return os.getenv("MCP_BRIDGE_ALLOW_SHELL", "").strip().lower() in {"1", "true", "yes"}


def _allowed_command_prefixes() -> list[str]:
    raw = os.getenv("MCP_BRIDGE_ALLOWED_COMMANDS", "")
    return [token.strip() for token in raw.split(",") if token.strip()]


@mcp.tool()
def get_pc_specs() -> dict[str, Any]:
    """원격 컴퓨터의 CPU, RAM, 디스크 및 OS 사양을 반환합니다."""
    mem = psutil.virtual_memory()
    disk = psutil.disk_usage(_default_disk_path())
    return {
        "hostname": platform.node(),
        "os": f"{platform.system()} {platform.release()}",
        "cpu_cores_logical": psutil.cpu_count(logical=True),
        "cpu_usage_percent": psutil.cpu_percent(interval=1),
        "ram_total_gb": round(mem.total / (1024**3), 2),
        "ram_available_gb": round(mem.available / (1024**3), 2),
        "disk_total_gb": round(disk.total / (1024**3), 2),
        "disk_free_gb": round(disk.free / (1024**3), 2),
    }


@mcp.tool()
def get_gpu_status() -> dict[str, Any]:
    """원격 컴퓨터의 NVIDIA GPU 모델명, 사용률(%), VRAM(MB), 온도(°C)를 반환합니다."""
    try:
        cmd = [
            "nvidia-smi",
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits",
        ]
        result = subprocess.run(cmd, capture_output=True, text=True, timeout=10, check=False)
        if result.returncode != 0:
            return {"error": result.stderr.strip() or "nvidia-smi 실행 실패"}

        lines = result.stdout.strip().splitlines()
        if not lines:
            return {"error": "nvidia-smi 출력이 비어 있습니다."}
        name, util, mem_used, mem_total, temp = [x.strip() for x in lines[0].split(",")]
        mem_used_i = int(mem_used)
        mem_total_i = int(mem_total)
        return {
            "gpu_name": name,
            "gpu_utilization_percent": int(util),
            "vram_used_mb": mem_used_i,
            "vram_total_mb": mem_total_i,
            "vram_usage_percent": round(mem_used_i / mem_total_i * 100, 1) if mem_total_i else 0.0,
            "temperature_c": int(temp),
        }
    except FileNotFoundError:
        return {"error": "nvidia-smi를 찾을 수 없습니다. NVIDIA 드라이버 설치 상태를 확인하세요."}
    except Exception as exc:
        return {"error": f"GPU 조회 오류: {exc}"}


@mcp.tool()
def run_command(command: str) -> str:
    """opt-in 가드(MCP_BRIDGE_ALLOW_SHELL=1)가 활성화된 경우 허용된 명령어를 실행합니다."""
    if not _is_shell_enabled():
        return (
            "보안 정책에 의해 쉘 실행이 비활성화되어 있습니다. "
            "필요 시 MCP_BRIDGE_ALLOW_SHELL=1 환경변수를 설정하세요."
        )

    cleaned = command.strip()
    if not cleaned:
        return "실행 오류: 빈 명령어입니다."

    allowlist = _allowed_command_prefixes()
    if allowlist:
        parts = shlex.split(cleaned)
        if not parts or parts[0] not in allowlist:
            return f"허용되지 않은 명령어입니다. 허용 목록: {', '.join(allowlist)}"

    try:
        result = subprocess.run(
            cleaned, shell=True, capture_output=True, text=True, timeout=30, check=False
        )
        return result.stdout if result.returncode == 0 else result.stderr
    except Exception as exc:
        return f"실행 오류: {exc}"


if __name__ == "__main__":
    host = os.getenv("MCP_BRIDGE_HOST", "127.0.0.1")
    port = int(os.getenv("MCP_BRIDGE_PORT", "8000"))
    mcp.run(transport="sse", host=host, port=port)
