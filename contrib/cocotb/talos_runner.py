"""cocotb runner for the Talos SystemVerilog simulator.

Usage (Python runner)::

    import talos_runner                      # registers "talos" with cocotb
    from cocotb_tools.runner import get_runner

    runner = get_runner("talos")
    runner.build(sources=["dut.sv"], hdl_toplevel="dut", timescale=("1ns", "1ps"))
    runner.test(hdl_toplevel="dut", test_module="test_dut")

The talos binary is ``$TALOS`` if set, else ``talos`` from ``PATH``; extra
talos options (e.g. ``--two-state``) come from ``$TALOS_FLAGS`` or the
``talos_flags`` attribute. Talos compiles and simulates in one step, so the
build step only checks the sources (``talos check``) and remembers the
options for the test step.
"""

from __future__ import annotations

import os
import shlex
import shutil
from collections.abc import Mapping, Sequence
from pathlib import Path

import cocotb_tools.config
import cocotb_tools.runner as _runner
from cocotb_tools.runner import Runner, Verilog

__all__ = ["Talos"]


class Talos(Runner):
    """Implementation of :class:`~cocotb_tools.runner.Runner` for Talos.

    * ``hdl_toplevel`` argument to :meth:`build` is required.
    * ``waves=True`` writes ``<build_dir>/<toplevel>.vcd``.
    """

    supported_gpi_interfaces = {"verilog": ["vpi"]}

    def __init__(self) -> None:
        self.talos_bin: str = os.environ.get("TALOS", "talos")
        self.talos_flags: list[str] = shlex.split(os.environ.get("TALOS_FLAGS", ""))
        super().__init__()

    def _simulator_in_path(self) -> None:
        if shutil.which(self.talos_bin) is None:
            raise SystemExit(f"ERROR: talos executable not found ({self.talos_bin})")

    def _get_include_options(self, includes: Sequence[os.PathLike | str]) -> list[str]:
        return [f"-I{i}" for i in includes]

    def _get_define_options(self, defines: Mapping[str, object]) -> list[str]:
        return [f"-D{n}={v}" for n, v in defines.items()]

    def _get_parameter_options(self, parameters: Mapping[str, object]) -> list[str]:
        out = []
        for n, v in parameters.items():
            if isinstance(v, str) and not v.startswith('"') and not v[:1].isdigit():
                v = f'"{v}"'
            out.append(f"-P{n}={v}")
        return out

    def _dump_file(self) -> Path:
        return self.build_dir / "cocotb_talos_dump.v"

    def _common_args(self) -> list[str]:
        sources = self._sources + self._verilog_sources
        for source in sources:
            if source.tag is not Verilog:
                raise ValueError(
                    f"Talos only supports Verilog. {str(source.value)!r} cannot be compiled."
                )
        args = list(self.talos_flags)
        args += ["-s", str(self.hdl_toplevel)]
        if self.timescale is not None:
            args += ["--timescale", "{}/{}".format(*self.timescale)]
        args += self._get_define_options(self.defines)
        args += self._get_include_options(self.includes)
        args += self._get_parameter_options(self.parameters)
        args += [str(a.value) for a in self._build_args if a.tag in (Verilog, None)]
        args += [str(s.value) for s in sources]
        if self.waves:
            dump = self._dump_file()
            with open(dump, "w") as f:
                f.write("module cocotb_talos_dump();\ninitial begin\n")
                f.write(f'    $dumpfile("{self.build_dir / self.hdl_toplevel}.vcd");\n')
                f.write(f"    $dumpvars(0, {self.hdl_toplevel});\nend\nendmodule\n")
            args += ["-s", "cocotb_talos_dump", str(dump)]
        return args

    def _build_command(self) -> list[list[str]]:
        if self.hdl_toplevel is None:
            raise ValueError("hdl_toplevel argument is required for Talos builds")
        self._talos_args = self._common_args()
        return [[self.talos_bin, "check", *self._talos_args]]

    def _test_command(self) -> list[list[str]]:
        if self.pre_cmd is not None:
            raise RuntimeError("pre_cmd is not supported by Talos")
        args = getattr(self, "_talos_args", None) or self._common_args()
        lib = cocotb_tools.config.lib_name_path("vpi", "icarus")
        return [
            [
                *self._get_sim_cmd_prefix(),
                self.talos_bin,
                "run",
                "--vpi",
                str(lib),
                *self.test_args,
                *args,
                *self.plusargs,
                *self._get_sim_cmd_suffix(),
            ]
        ]


# make get_runner("talos") work
_runner.SUPPORTED_RUNNERS["talos"] = Talos
