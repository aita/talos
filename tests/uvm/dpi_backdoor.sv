// UVM with its DPI-C code (--uvm-dpi, no UVM_NO_DPI): register-model
// backdoor access to the registers of a real DUT (poke / peek, backdoor
// write / read / mirror, a register made of two HDL slices, a memory, the
// built-in uvm_reg_mem_hdl_paths_seq), and the uvm_hdl_* routines on
// variables, nets, bits and part selects: deposit, read, force, release,
// release_and_read, force_time, check_path, and an unknown path (reported
// by the C code through the exported m__uvm_report_dpi).
// uvm-tests: backdoor_test
// uvm-dpi
`include "uvm_macros.svh"
import uvm_pkg::*;

module dut(input logic clk);
  logic [7:0] ctrl;
  logic [7:0] data_lo, data_hi;
  logic [7:0] mem [0:15];
  logic [7:0] cnt;
  wire  [7:0] status = ~ctrl;
  initial begin
    ctrl = 8'h01; data_lo = 8'h00; data_hi = 8'h00; cnt = 0;
    foreach (mem[i]) mem[i] = 8'h10 + i;
  end
  always @(posedge clk) cnt <= cnt + 1;
endmodule

class ctrl_reg extends uvm_reg;
  `uvm_object_utils(ctrl_reg)
  rand uvm_reg_field f;
  function new(string name = "ctrl_reg"); super.new(name, 8, UVM_NO_COVERAGE); endfunction
  virtual function void build();
    f = uvm_reg_field::type_id::create("f");
    f.configure(this, 8, 0, "RW", 0, 8'h01, 1, 1, 1);
  endfunction
endclass

class data_reg extends uvm_reg;
  `uvm_object_utils(data_reg)
  rand uvm_reg_field lo, hi;
  function new(string name = "data_reg"); super.new(name, 16, UVM_NO_COVERAGE); endfunction
  virtual function void build();
    lo = uvm_reg_field::type_id::create("lo");
    lo.configure(this, 8, 0, "RW", 0, 8'h00, 1, 1, 0);
    hi = uvm_reg_field::type_id::create("hi");
    hi.configure(this, 8, 8, "RW", 0, 8'h00, 1, 1, 0);
  endfunction
endclass

class status_reg extends uvm_reg;
  `uvm_object_utils(status_reg)
  uvm_reg_field f;
  function new(string name = "status_reg"); super.new(name, 8, UVM_NO_COVERAGE); endfunction
  virtual function void build();
    f = uvm_reg_field::type_id::create("f");
    f.configure(this, 8, 0, "RO", 0, 8'hfe, 1, 0, 1);
  endfunction
endclass

class dut_block extends uvm_reg_block;
  `uvm_object_utils(dut_block)
  rand ctrl_reg ctrl;
  rand data_reg data;
  status_reg status;
  uvm_mem mem;
  function new(string name = "dut_block"); super.new(name, UVM_NO_COVERAGE); endfunction
  virtual function void build();
    default_map = create_map("map", 'h0, 1, UVM_LITTLE_ENDIAN);
    ctrl = ctrl_reg::type_id::create("ctrl");
    ctrl.configure(this, null, "ctrl");
    ctrl.build();
    data = data_reg::type_id::create("data");
    data.configure(this);
    data.add_hdl_path_slice("data_lo", 0, 8);
    data.add_hdl_path_slice("data_hi", 8, 8);
    data.build();
    status = status_reg::type_id::create("status");
    status.configure(this, null, "status");
    status.build();
    mem = new("mem", 16, 8, "RW", UVM_NO_COVERAGE);
    mem.configure(this, "mem");
    default_map.add_reg(ctrl, 'h0, "RW");
    default_map.add_reg(data, 'h1, "RW");
    default_map.add_reg(status, 'h3, "RO");
    default_map.add_mem(mem, 'h10, "RW");
    add_hdl_path("top.u_dut");
    lock_model();
  endfunction
endclass

class backdoor_test extends uvm_test;
  `uvm_component_utils(backdoor_test)
  dut_block blk;
  function new(string name, uvm_component parent); super.new(name, parent); endfunction
  function void build_phase(uvm_phase phase);
    blk = dut_block::type_id::create("blk");
    blk.build();
    blk.reset();
  endfunction

  function void show(string what, string path);
    uvm_hdl_data_t v;
    int ok = uvm_hdl_read(path, v);
    `uvm_info("HDL", $sformatf("%s: read %s ok=%0d value=%h", what, path, ok, v[15:0]), UVM_LOW)
  endfunction

  task run_phase(uvm_phase phase);
    uvm_status_e st;
    uvm_reg_data_t v;
    uvm_reg_mem_hdl_paths_seq paths;
    phase.raise_objection(this);
    #1;
    // register model backdoor
    blk.ctrl.peek(st, v);
    `uvm_info("REG", $sformatf("ctrl peek %s %h", st.name(), v), UVM_LOW)
    blk.ctrl.poke(st, 8'h5a);
    `uvm_info("REG", $sformatf("ctrl poke %s: DUT ctrl=%h mirrored=%h", st.name(), top.u_dut.ctrl, blk.ctrl.get_mirrored_value()), UVM_LOW)
    blk.data.write(st, 16'hbeef, UVM_BACKDOOR);
    `uvm_info("REG", $sformatf("data backdoor write %s: DUT hi=%h lo=%h", st.name(), top.u_dut.data_hi, top.u_dut.data_lo), UVM_LOW)
    blk.data.read(st, v, UVM_BACKDOOR);
    `uvm_info("REG", $sformatf("data backdoor read %s %h", st.name(), v), UVM_LOW)
    top.u_dut.data_lo = 8'h42;
    blk.data.mirror(st, UVM_NO_CHECK, UVM_BACKDOOR);
    `uvm_info("REG", $sformatf("data mirror %s mirrored=%h", st.name(), blk.data.get_mirrored_value()), UVM_LOW)
    blk.status.mirror(st, UVM_CHECK, UVM_BACKDOOR);
    `uvm_info("REG", $sformatf("status mirror %s mirrored=%h", st.name(), blk.status.get_mirrored_value()), UVM_LOW)
    blk.mem.peek(st, 5, v);
    `uvm_info("MEM", $sformatf("mem[5] peek %s %h", st.name(), v), UVM_LOW)
    blk.mem.poke(st, 3, 8'h77);
    `uvm_info("MEM", $sformatf("mem[3] poke %s: DUT mem[3]=%h", st.name(), top.u_dut.mem[3]), UVM_LOW)
    paths = uvm_reg_mem_hdl_paths_seq::type_id::create("paths");
    paths.model = blk;
    paths.start(null);
    `uvm_info("REG", "hdl paths checked", UVM_LOW)

    // uvm_hdl_* on paths
    `uvm_info("HDL", $sformatf("check_path ctrl=%0d nope=%0d mem[2]=%0d ctrl[7:4]=%0d",
      uvm_hdl_check_path("top.u_dut.ctrl"), uvm_hdl_check_path("top.u_dut.nope"),
      uvm_hdl_check_path("top.u_dut.mem[2]"), uvm_hdl_check_path("top.u_dut.ctrl[7:4]")), UVM_LOW)
    void'(uvm_hdl_deposit("top.u_dut.ctrl", 8'h00));
    void'(uvm_hdl_deposit("top.u_dut.ctrl[0]", 1'b1));
    void'(uvm_hdl_deposit("top.u_dut.ctrl[7:4]", 4'hc));
    show("bit and part deposits", "top.u_dut.ctrl");
    show("part", "top.u_dut.ctrl[7:4]");
    show("indexed part", "top.u_dut.ctrl[1+:3]");
    #1;
    show("net", "top.u_dut.status");
    // force / release of a net driven by a continuous assignment
    `uvm_info("HDL", $sformatf("force status ok=%0d", uvm_hdl_force("top.u_dut.status", 8'h33)), UVM_LOW)
    #1 void'(uvm_hdl_deposit("top.u_dut.ctrl", 8'h0f));
    #1 `uvm_info("HDL", $sformatf("forced status=%h (ctrl=%h)", top.u_dut.status, top.u_dut.ctrl), UVM_LOW)
    `uvm_info("HDL", $sformatf("release ok=%0d status=%h", uvm_hdl_release("top.u_dut.status"), top.u_dut.status), UVM_LOW)
    // force / release of a variable written by a clocked process
    #1 `uvm_info("HDL", $sformatf("force cnt ok=%0d", uvm_hdl_force("top.u_dut.cnt", 8'h80)), UVM_LOW)
    #25 show("forced counter", "top.u_dut.cnt");
    `uvm_info("HDL", $sformatf("release_and_read ok=%0d", uvm_hdl_release_and_read("top.u_dut.cnt", v)), UVM_LOW)
    show("released counter", "top.u_dut.cnt");
    #10 show("counting again", "top.u_dut.cnt");
    // a forced part select, then released
    void'(uvm_hdl_force("top.u_dut.ctrl[3:0]", 4'h5));
    top.u_dut.ctrl = 8'hff;
    show("part forced", "top.u_dut.ctrl");
    void'(uvm_hdl_release("top.u_dut.ctrl[3:0]"));
    top.u_dut.ctrl = 8'hee;
    show("part released", "top.u_dut.ctrl");
    // force for a time
    fork uvm_hdl_force_time("top.u_dut.ctrl", 8'h99, 5); join_none
    #1 show("force_time", "top.u_dut.ctrl");
    #10 top.u_dut.ctrl = 8'h12;
    show("after force_time", "top.u_dut.ctrl");
    // an unknown path
    show("unknown", "top.u_dut.nope");
    phase.drop_objection(this);
  endtask
endclass

module top;
  logic clk = 0;
  always #5 clk = ~clk;
  dut u_dut(.clk(clk));
  initial run_test();
endmodule
