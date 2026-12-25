# mcp_bridge

FastMCP 기반의 경량 원격 PC 모니터링 및 명령 실행 MCP 서버(`Remote-PC-Bridge`)입니다.

## 제공 도구 (MCP Tools)

- `get_pc_specs()`: 호스트명, OS, 논리 CPU 코어 수 및 사용률, RAM(전체/가용), `C:\` 디스크 용량 조회
- `get_gpu_status()`: `nvidia-smi`를 통한 NVIDIA GPU 모델명, 사용률(%), VRAM 사용량(MB/%), 온도(°C) 조회
- `run_command(command)`: 원격 PC에서 쉘 명령 실행 및 출력 반환 (타임아웃 30초)

## 설치 및 실행

```bash
pip install -r requirements.txt
python pc_bridge_mcp.py
```

기본적으로 SSE 전송 방식으로 `0.0.0.0:8000`에서 실행됩니다.

## 보안 주의사항

> [!WARNING]
> `run_command` 도구는 임의의 쉘 명령을 실행할 수 있으며, 기본 설정은 `0.0.0.0:8000`에 바인딩됩니다.
> 공용 네트워크에 직접 노출하지 말고, **Tailscale / 로컬 LAN / 방화벽으로 제한된 신뢰할 수 있는 네트워크**에서만 사용하세요.

## 라이선스

MIT License — 자세한 내용은 [LICENSE](LICENSE)를 참고하세요.
