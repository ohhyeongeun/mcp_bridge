"""Unit tests for pc_bridge_mcp telemetry tools and shell safety guards."""

from __future__ import annotations

import importlib
import sys
import types
from types import SimpleNamespace


def _load_bridge_module(monkeypatch):
    """Import pc_bridge_mcp with lightweight stubs if psutil/fastmcp are absent."""
    if "fastmcp" not in sys.modules:
        fake_fastmcp = types.ModuleType("fastmcp")

        class _FakeFastMCP:
            def __init__(self, name: str) -> None:
                self.name = name

            def tool(self):
                def _decorator(fn):
                    return fn

                return _decorator

            def run(self, **kwargs):
                return kwargs

        fake_fastmcp.FastMCP = _FakeFastMCP
        monkeypatch.setitem(sys.modules, "fastmcp", fake_fastmcp)

    if "psutil" not in sys.modules:
        fake_psutil = types.ModuleType("psutil")
        fake_psutil.virtual_memory = lambda: SimpleNamespace(
            total=16 * 1024**3, available=8 * 1024**3
        )
        fake_psutil.disk_usage = lambda _p: SimpleNamespace(total=500 * 1024**3, free=200 * 1024**3)
        fake_psutil.cpu_count = lambda logical=True: 8
        fake_psutil.cpu_percent = lambda interval=1: 12.5
        monkeypatch.setitem(sys.modules, "psutil", fake_psutil)

    sys.modules.pop("pc_bridge_mcp", None)
    return importlib.import_module("pc_bridge_mcp")


def test_get_pc_specs(monkeypatch) -> None:
    mod = _load_bridge_module(monkeypatch)
    monkeypatch.setattr(
        mod.psutil,
        "virtual_memory",
        lambda: SimpleNamespace(total=32 * 1024**3, available=16 * 1024**3),
    )
    monkeypatch.setattr(
        mod.psutil,
        "disk_usage",
        lambda _p: SimpleNamespace(total=1000 * 1024**3, free=400 * 1024**3),
    )
    monkeypatch.setattr(mod.psutil, "cpu_count", lambda logical=True: 16)
    monkeypatch.setattr(mod.psutil, "cpu_percent", lambda interval=1: 25.0)

    specs = mod.get_pc_specs()
    assert specs["cpu_cores_logical"] == 16
    assert specs["ram_total_gb"] == 32.0
    assert specs["disk_free_gb"] == 400.0


def test_get_gpu_status_success_and_missing(monkeypatch) -> None:
    mod = _load_bridge_module(monkeypatch)

    monkeypatch.setattr(
        mod.subprocess,
        "run",
        lambda *a, **kw: SimpleNamespace(
            returncode=0, stdout="NVIDIA RTX 4090, 42, 6144, 24576, 58\n", stderr=""
        ),
    )
    gpu = mod.get_gpu_status()
    assert gpu["gpu_name"] == "NVIDIA RTX 4090"
    assert gpu["vram_usage_percent"] == 25.0
    assert gpu["temperature_c"] == 58

    def _raise_missing(*a, **kw):
        raise FileNotFoundError("nvidia-smi")

    monkeypatch.setattr(mod.subprocess, "run", _raise_missing)
    missing = mod.get_gpu_status()
    assert "error" in missing


def test_run_command_respects_opt_in_and_allowlist(monkeypatch) -> None:
    mod = _load_bridge_module(monkeypatch)
    monkeypatch.delenv("MCP_BRIDGE_ALLOW_SHELL", raising=False)
    monkeypatch.delenv("MCP_BRIDGE_ALLOWED_COMMANDS", raising=False)

    blocked = mod.run_command("echo hi")
    assert "비활성화" in blocked

    monkeypatch.setenv("MCP_BRIDGE_ALLOW_SHELL", "1")
    monkeypatch.setenv("MCP_BRIDGE_ALLOWED_COMMANDS", "echo,uptime")
    denied = mod.run_command("rm -rf /")
    assert "허용되지 않은" in denied

    monkeypatch.setattr(
        mod.subprocess,
        "run",
        lambda *a, **kw: SimpleNamespace(returncode=0, stdout="hello\n", stderr=""),
    )
    ok = mod.run_command("echo hello")
    assert ok == "hello\n"
