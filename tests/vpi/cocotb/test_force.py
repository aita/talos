"""cocotb force / release tests of dut.sv on signals compiled code writes
(an always_ff, an always @*, a continuous assignment): run on Talos with
and without the JIT, and on Icarus."""

import cocotb
from cocotb.clock import Clock
from cocotb.handle import Force, Release
from cocotb.triggers import ClockCycles, FallingEdge, ReadOnly, RisingEdge, Timer, ValueChange


async def start(dut):
    cocotb.start_soon(Clock(dut.clk, 10, unit="ns").start())
    dut.rst.value = 1
    dut.en.value = 0
    dut.a.value = 1
    dut.b.value = 2
    await ClockCycles(dut.clk, 2)
    await FallingEdge(dut.clk)
    dut.rst.value = 0
    dut.en.value = 1
    # (long enough for the JIT to run compiled code)
    await ClockCycles(dut.clk, 40)
    await FallingEdge(dut.clk)


@cocotb.test()
async def test_force_flop(dut):
    """a forced always_ff output holds across clock edges, its readers see
    the forced value, and after the release it keeps that value until the
    next clock edge writes it"""
    await start(dut)
    assert dut.count.value == 40
    dut.count.value = Force(100)
    await ReadOnly()
    assert dut.count.value == 100
    changes = []

    async def watch():
        while True:
            await ValueChange(dut.stage[1].q)
            changes.append(int(dut.stage[1].q.value))

    w = cocotb.start_soon(watch())
    for _ in range(3):
        await RisingEdge(dut.clk)
        await ReadOnly()
        assert dut.count.value == 100
        assert dut.stage[0].q.value == 100
        assert dut.stage[2].q.value == 102
    w.cancel()
    assert changes == [101], changes
    await FallingEdge(dut.clk)
    dut.count.value = Release()
    await Timer(1, unit="ns")
    assert dut.count.value == 100
    await RisingEdge(dut.clk)
    await ReadOnly()
    assert dut.count.value == 101
    await RisingEdge(dut.clk)
    await ReadOnly()
    assert dut.count.value == 102
    assert dut.stage[0].q.value == 101


@cocotb.test()
async def test_force_comb(dut):
    """forced always @* and continuous assignment outputs: the variable
    keeps the forced value after the release until its inputs change, the
    net goes back to its driver at once"""
    await start(dut)
    dut.a.value = 0x0F
    dut.b.value = 0x35
    await Timer(1, unit="ns")
    assert dut.lo_hi.value == 0x0F35
    assert dut.comb_and.value == 0x05
    dut.lo_hi.value = Force(0xBEEF)
    dut.comb_and.value = Force(0xAA)
    await Timer(1, unit="ns")
    assert dut.lo_hi.value == 0xBEEF
    assert dut.comb_and.value == 0xAA
    dut.a.value = 0xFF
    await Timer(1, unit="ns")
    assert dut.lo_hi.value == 0xBEEF
    assert dut.comb_and.value == 0xAA
    await ClockCycles(dut.clk, 2)
    await ReadOnly()
    # the adder reads the inputs, not the forced outputs
    assert dut.sum.value == 0xFF + 0x35
    await Timer(1, unit="ns")
    dut.lo_hi.value = Release()
    dut.comb_and.value = Release()
    await Timer(1, unit="ns")
    assert dut.lo_hi.value == 0xBEEF
    assert dut.comb_and.value == 0x35
    dut.b.value = 0x01
    await Timer(1, unit="ns")
    assert dut.lo_hi.value == 0xFF01
    assert dut.comb_and.value == 0x01
