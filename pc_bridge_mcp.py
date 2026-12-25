import platform
import subprocess
import psutil
from fastmcp import FastMCP

mcp = FastMCP("Remote-PC-Bridge")

@mcp.tool()
def get_pc_specs() -> dict:
    """원격 컴퓨터의 CPU, RAM, 디스크 및 OS 사양을 반환합니다."""
    mem = psutil.virtual_memory()
    disk = psutil.disk_usage('C:\\')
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
def get_gpu_status() -> dict:
    """원격 컴퓨터의 NVIDIA GPU 모델명, 사용률(%), VRAM(MB), 온도(°C)를 반환합니다."""
    try:
        cmd = [
            "nvidia-smi",
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits"
        ]
        result = subprocess.run(cmd, capture_output=True, text=True, timeout=10)
        if result.returncode != 0:
            return {"error": result.stderr.strip() or "nvidia-smi 실행 실패"}

        line = result.stdout.strip().splitlines()[0]
        name, util, mem_used, mem_total, temp = [x.strip() for x in line.split(",")]
        return {
            "gpu_name": name,
            "gpu_utilization_percent": int(util),
            "vram_used_mb": int(mem_used),
            "vram_total_mb": int(mem_total),
            "vram_usage_percent": round(int(mem_used) / int(mem_total) * 100, 1),
            "temperature_c": int(temp),
        }
    except FileNotFoundError:
        return {"error": "nvidia-smi를 찾을 수 없습니다. NVIDIA 드라이버 설치 상태를 확인하세요."}
    except Exception as e:
        return {"error": f"GPU 조회 오류: {str(e)}"}

@mcp.tool()
def run_command(command: str) -> str:
    """원격 컴퓨터에서 쉘 명령어를 실행하고 결과를 반환합니다."""
    try:
        result = subprocess.run(
            command, shell=True, capture_output=True, text=True, timeout=30
        )
        return result.stdout if result.returncode == 0 else result.stderr
    except Exception as e:
        return f"실행 오류: {str(e)}"

if __name__ == "__main__":
    mcp.run(transport="sse", host="0.0.0.0", port=8000)
