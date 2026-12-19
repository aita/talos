// A small register model: two registers with fields in a block, a map with
// an adapter to a simple bus agent whose driver models the register file;
// front-door writes/reads, mirror checks, reset values, desired/mirrored
// values and field access policies.
// uvm-tests: reg_test
`include "uvm_macros.svh"
import uvm_pkg::*;

class bus_item extends uvm_sequence_item;
  bit        write;
  bit [7:0]  addr;
  bit [31:0] data;
  `uvm_object_utils(bus_item)
  function new(string name = "bus_item"); super.new(name); endfunction
endclass

class bus_driver extends uvm_driver #(bus_item);
  `uvm_component_utils(bus_driver)
  bit [31:0] mem[bit [7:0]];
  function new(string name, uvm_component parent); super.new(name, parent); endfunction
  task run_phase(uvm_phase phase);
    forever begin
      seq_item_port.get_next_item(req);
      #10;
      if (req.write) mem[req.addr] = req.data;
      else req.data = mem.exists(req.addr) ? mem[req.addr] : 32'h0;
      `uvm_info("BUS", $sformatf("%s addr=%h data=%h", req.write ? "WR" : "RD", req.addr, req.data), UVM_LOW)
      seq_item_port.item_done();
    end
  endtask
endclass

class bus_adapter extends uvm_reg_adapter;
  `uvm_object_utils(bus_adapter)
  function new(string name = "bus_adapter"); super.new(name); endfunction
  function uvm_sequence_item reg2bus(const ref uvm_reg_bus_op rw);
    bus_item it = bus_item::type_id::create("it");
    it.write = (rw.kind == UVM_WRITE);
    it.addr = rw.addr;
    it.data = rw.data;
    return it;
  endfunction
  function void bus2reg(uvm_sequence_item bus_item_, ref uvm_reg_bus_op rw);
    bus_item it;
    if (!$cast(it, bus_item_)) `uvm_fatal("ADAPT", "wrong item type")
    rw.kind = it.write ? UVM_WRITE : UVM_READ;
    rw.addr = it.addr;
    rw.data = it.data;
    rw.status = UVM_IS_OK;
  endfunction
endclass

class ctrl_reg extends uvm_reg;
  `uvm_object_utils(ctrl_reg)
  rand uvm_reg_field enable;
  rand uvm_reg_field mode;
  uvm_reg_field status;
  function new(string name = "ctrl_reg"); super.new(name, 32, UVM_NO_COVERAGE); endfunction
  virtual function void build();
    enable = uvm_reg_field::type_id::create("enable");
    enable.configure(this, 1, 0, "RW", 0, 1'b0, 1, 1, 0);
    mode = uvm_reg_field::type_id::create("mode");
    mode.configure(this, 3, 1, "RW", 0, 3'h2, 1, 1, 0);
    status = uvm_reg_field::type_id::create("status");
    status.configure(this, 4, 8, "RO", 0, 4'h5, 1, 0, 0);
  endfunction
endclass

class data_reg extends uvm_reg;
  `uvm_object_utils(data_reg)
  rand uvm_reg_field value;
  function new(string name = "data_reg"); super.new(name, 32, UVM_NO_COVERAGE); endfunction
  virtual function void build();
    value = uvm_reg_field::type_id::create("value");
    value.configure(this, 32, 0, "RW", 0, 32'hdeadbeef, 1, 1, 0);
  endfunction
endclass

class my_block extends uvm_reg_block;
  `uvm_object_utils(my_block)
  rand ctrl_reg ctrl;
  rand data_reg data;
  function new(string name = "my_block"); super.new(name, UVM_NO_COVERAGE); endfunction
  virtual function void build();
    default_map = create_map("map", 'h0, 4, UVM_LITTLE_ENDIAN);
    ctrl = ctrl_reg::type_id::create("ctrl");
    ctrl.configure(this, null, "");
    ctrl.build();
    data = data_reg::type_id::create("data");
    data.configure(this, null, "");
    data.build();
    default_map.add_reg(ctrl, 'h0, "RW");
    default_map.add_reg(data, 'h4, "RW");
    lock_model();
  endfunction
endclass

class reg_test extends uvm_test;
  `uvm_component_utils(reg_test)
  my_block blk;
  uvm_sequencer #(bus_item) sqr;
  bus_driver drv;
  bus_adapter adapter;
  function new(string name, uvm_component parent); super.new(name, parent); endfunction
  function void build_phase(uvm_phase phase);
    blk = my_block::type_id::create("blk");
    blk.build();
    sqr = uvm_sequencer#(bus_item)::type_id::create("sqr", this);
    drv = bus_driver::type_id::create("drv", this);
    adapter = bus_adapter::type_id::create("adapter");
  endfunction
  function void connect_phase(uvm_phase phase);
    drv.seq_item_port.connect(sqr.seq_item_export);
    blk.default_map.set_sequencer(sqr, adapter);
    blk.default_map.set_auto_predict(1);
  endfunction
  task run_phase(uvm_phase phase);
    uvm_status_e st;
    uvm_reg_data_t v;
    uvm_reg regs[$];
    phase.raise_objection(this);
    blk.get_registers(regs);
    foreach (regs[i])
      `uvm_info("MODEL", $sformatf("%s at %h reset=%h", regs[i].get_full_name(), regs[i].get_address(), regs[i].get_reset()), UVM_LOW)
    blk.ctrl.write(st, 32'h0000_0007);
    `uvm_info("REG", $sformatf("ctrl write status=%s mirrored=%h", st.name(), blk.ctrl.get_mirrored_value()), UVM_LOW)
    blk.data.write(st, 32'h1234_5678);
    blk.data.read(st, v);
    `uvm_info("REG", $sformatf("data read %h status=%s", v, st.name()), UVM_LOW)
    blk.ctrl.mode.set(3'h5);
    `uvm_info("REG", $sformatf("desired=%h mirrored=%h needs_update=%0d", blk.ctrl.get(), blk.ctrl.get_mirrored_value(), blk.ctrl.needs_update()), UVM_LOW)
    blk.update(st);
    blk.ctrl.mirror(st, UVM_CHECK);
    `uvm_info("REG", $sformatf("after update mode=%h enable=%h", blk.ctrl.mode.get_mirrored_value(), blk.ctrl.enable.get_mirrored_value()), UVM_LOW)
    blk.reset();
    `uvm_info("REG", $sformatf("after reset ctrl=%h data=%h", blk.ctrl.get(), blk.data.get()), UVM_LOW)
    phase.drop_objection(this);
  endtask
endclass

module top;
  initial run_test();
endmodule
