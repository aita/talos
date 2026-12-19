"""more cocotb tests of dut.sv: wide and signed values, force/release,
immediate writes, value-change triggers, concurrent tasks"""

import cocotb
from cocotb.clock import Clock
from cocotb.handle import Force, Release, Immediate, Freeze
from cocotb.triggers import Edge, First, ReadOnly, RisingEdge, Timer, ValueChange
from cocotb.types import LogicArray


@cocotb.test()
async def test_wide_signed(dut):
    dut.wide.value = (1 << 99) | 0x1234_5678_9ABC_DEF0
    await Timer(1, unit="ns")
    assert int(dut.wide.value) == (1 << 99) | 0x1234_5678_9ABC_DEF0
    assert int(dut.wide_inv.value) == ((1 << 100) - 1) ^ int(dut.wide.value)
    assert dut.sval.value.to_signed() == -5
    dut.sval.value = -100
    await Timer(1, unit="ns")
    assert dut.sval.value.to_signed() == -100
    dut.a.value = LogicArray("1010XZ01")
    await Timer(1, unit="ns")
    assert str(dut.a.value) == "1010XZ01"
    assert str(dut.lo_hi.value)[:8] == "1010XZ01"


@cocotb.test()
async def test_force_release(dut):
    dut.en.value = 0
    dut.rst.value = 0
    await Timer(1, unit="ns")
    assert dut.forced_w.value == 0
    dut.forced_w.value = Force(1)
    await Timer(1, unit="ns")
    assert dut.forced_w.value == 1
    dut.en.value = 1
    await Timer(1, unit="ns")
    assert dut.forced_w.value == 1
    dut.forced_w.value = Release()
    dut.rst.value = 1
    await Timer(1, unit="ns")
    assert dut.forced_w.value == 1
    dut.rst.value = 0
    await Timer(1, unit="ns")
    assert dut.forced_w.value == 0
    # immediate write
    dut.b.value = Immediate(9)
    assert dut.b.value == 9


@cocotb.test()
async def test_triggers(dut):
    clk = Clock(dut.clk, 4, unit="ns")
    cocotb.start_soon(clk.start())
    seen = []

    async def watch():
        while True:
            await ValueChange(dut.clk)
            seen.append(int(dut.clk.value))

    w = cocotb.start_soon(watch())
    await Timer(20, unit="ns")
    w.cancel()
    assert len(seen) >= 9, seen
    t = await First(RisingEdge(dut.clk), Timer(100, unit="ns"))
    assert isinstance(t, RisingEdge)
    await Edge(dut.clk)
    await ReadOnly()
    assert dut.clk.value == 0


@cocotb.test()
async def test_inputs_with_clock_edge(dut):
    """inputs written together with a clock edge (writes scheduled with
    vpiInertialDelay): at the edge, the inputs have reached the continuous
    assignment copying them (a net copy propagates at once in iverilog)"""
    dut.clk.value = 0
    dut.a.value = 0
    await Timer(1, unit="ns")
    assert dut.a_buf.value == 0
    dut.a.value = 0x0F
    dut.clk.value = 1
    await RisingEdge(dut.clk)
    assert dut.a_buf.value == 0x0F


@cocotb.test()
async def test_comb_before_clock_edge(dut):
    """inputs written before a clock edge in the same time step: each write
    of vpi_put_value is an update of its own, so the always @* reading the
    inputs runs before the flop reading its output is clocked"""
    dut.clk.value = 0
    dut.a.value = 0
    dut.b.value = 0
    await Timer(1, unit="ns")
    dut.a.value = 0x12
    dut.b.value = 0x34
    dut.clk.value = 1
    await RisingEdge(dut.clk)
    await ReadOnly()
    assert dut.lo_hi_q.value == 0x1234
