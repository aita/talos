"""cocotb tests of dut.sv, run on Talos (interpreter and --jit) and on Icarus."""

import cocotb
from cocotb.clock import Clock
from cocotb.handle import Immediate
from cocotb.triggers import ClockCycles, FallingEdge, ReadOnly, RisingEdge, Timer, ReadWrite


async def reset(dut):
    dut.rst.value = 1
    dut.en.value = 0
    dut.a.value = 0
    dut.b.value = 0
    await ClockCycles(dut.clk, 2)
    dut.rst.value = 0
    await RisingEdge(dut.clk)


@cocotb.test()
async def test_deposit_on_assigned_net(dut):
    """a value deposited on a net whose continuous assignment never changes
    lasts until the assignment runs again (here: never), also with the
    compiled settle pass that runs combinational logic after clock edges
    (first: later tests make the JIT hand that pass back)"""
    dut.clk.value = 0
    await Timer(1, unit="ns")
    dut.u_dep.r.value = Immediate(1)
    start = int(dut.dep_n.value)
    for _ in range(3):
        await Timer(1, unit="ns")
        dut.clk.value = 1
        await Timer(1, unit="ns")
        dut.clk.value = 0
        assert dut.u_dep.r.value == 1
    await ReadOnly()
    assert int(dut.dep_n.value) == (start + 3) % 16


@cocotb.test()
async def test_counter(dut):
    """the counter counts enabled cycles"""
    cocotb.start_soon(Clock(dut.clk, 10, unit="ns").start())
    await reset(dut)
    assert dut.count.value == 0
    dut.en.value = 1
    for n in range(1, 11):
        await RisingEdge(dut.clk)
        await ReadOnly()
        assert dut.count.value == n, f"count={int(dut.count.value)} expected {n}"
    await FallingEdge(dut.clk)
    dut.en.value = 0
    await ClockCycles(dut.clk, 3)
    await ReadOnly()
    assert dut.count.value == 10
    assert int(dut.cycles.value) >= 15
    dut._log.info("count=%d cycles=%d", int(dut.count.value), int(dut.cycles.value))


@cocotb.test()
async def test_adder(dut):
    """registered sum through a submodule, combinational and"""
    cocotb.start_soon(Clock(dut.clk, 10, unit="ns").start())
    await reset(dut)
    for a, b in [(1, 2), (200, 100), (255, 255), (0x55, 0xAA)]:
        dut.a.value = a
        dut.b.value = b
        await Timer(1, unit="ns")
        assert dut.comb_and.value == (a & b)
        await RisingEdge(dut.clk)
        await ReadOnly()
        assert dut.sum.value == a + b, f"{a}+{b} gave {int(dut.sum.value)}"
        assert dut.u_add.s.value == a + b
        await FallingEdge(dut.clk)


@cocotb.test()
async def test_hierarchy(dut):
    """parameters, generate scopes, memories, reals, time"""
    cocotb.start_soon(Clock(dut.clk, 10, unit="ns").start())
    assert dut.WIDTH.value == 8
    assert dut.u_add.W.value == 8
    await reset(dut)
    dut.en.value = 1
    await ClockCycles(dut.clk, 5)
    await ReadOnly()
    c = int(dut.count.value)
    for i in range(3):
        assert dut.stage[i].q.value == (c - 1 + i) & 0xFF, f"stage[{i}]"
    assert len(dut.mem) == 16
    await RisingEdge(dut.clk)
    # write a memory word from Python, read it back through the design
    dut.mem[4].value = 0xA5
    await RisingEdge(dut.clk)
    await RisingEdge(dut.clk)
    await ReadOnly()
    assert dut.rdata.value == 0xA5
    assert dut.ratio.value == 0.5
    assert len(dut.count) == 8
    names = {h._name for h in dut}
    for n in ["clk", "count", "u_add", "mem", "WIDTH"]:
        assert n in names, f"{n} not found in {sorted(names)}"
    dut._log.info("children: %s", sorted(names))


@cocotb.test()
async def test_timing(dut):
    """Timer resolution and ReadWrite / ReadOnly phases"""
    from cocotb.utils import get_sim_time
    t0 = get_sim_time("ps")
    await Timer(1234, unit="ps")
    assert get_sim_time("ps") - t0 == 1234
    dut.a.value = 7
    dut.b.value = 3
    await ReadWrite()
    await ReadOnly()
    assert dut.comb_and.value == 3
    await Timer(1, unit="ns")
    dut.a.value = 0xF0
    await Timer(1, unit="step")
    assert dut.comb_and.value == 0
