// uvm-tests: add_test corner_test
// A small UVM testbench: an adder DUT driven through a virtual interface by
// a sequencer/driver pair, observed by a monitor whose analysis port feeds a
// scoreboard; sequences, a factory type override, uvm_config_db,
// objections and the report summary.
`include "uvm_macros.svh"

interface add_if(input bit clk);
  logic [7:0] a, b;
  logic [8:0] sum;
  logic       valid;
endinterface

module adder(add_if vif);
  always @(posedge vif.clk)
    if (vif.valid) vif.sum <= vif.a + vif.b;
endmodule

package add_pkg;
  import uvm_pkg::*;

  class add_item extends uvm_sequence_item;
    rand bit [7:0] a, b;
    bit [8:0] sum;
    `uvm_object_utils_begin(add_item)
      `uvm_field_int(a, UVM_ALL_ON)
      `uvm_field_int(b, UVM_ALL_ON)
      `uvm_field_int(sum, UVM_ALL_ON)
    `uvm_object_utils_end
    function new(string name = "add_item"); super.new(name); endfunction
    function string convert2string();
      return $sformatf("a=%0d b=%0d sum=%0d", a, b, sum);
    endfunction
  endclass

  class add_seq extends uvm_sequence #(add_item);
    `uvm_object_utils(add_seq)
    int n = 4;
    function new(string name = "add_seq"); super.new(name); endfunction
    task body();
      for (int i = 0; i < n; i++) begin
        add_item it = add_item::type_id::create("it");
        start_item(it);
        it.a = 10 * i + 1;
        it.b = 200 + i;
        finish_item(it);
      end
    endtask
  endclass

  // replaces add_seq through a factory override: fixed corner values
  class corner_seq extends add_seq;
    `uvm_object_utils(corner_seq)
    function new(string name = "corner_seq"); super.new(name); endfunction
    task body();
      bit [7:0] vals[3] = '{0, 255, 128};
      foreach (vals[i]) begin
        add_item it = add_item::type_id::create("it");
        start_item(it);
        it.a = vals[i];
        it.b = vals[2 - i];
        finish_item(it);
      end
    endtask
  endclass

  class add_driver extends uvm_driver #(add_item);
    `uvm_component_utils(add_driver)
    virtual add_if vif;
    function new(string name, uvm_component parent); super.new(name, parent); endfunction
    function void build_phase(uvm_phase phase);
      if (!uvm_config_db#(virtual add_if)::get(this, "", "vif", vif))
        `uvm_fatal("NOVIF", "no virtual interface")
    endfunction
    task run_phase(uvm_phase phase);
      vif.valid <= 0;
      forever begin
        seq_item_port.get_next_item(req);
        @(negedge vif.clk);
        vif.a <= req.a;
        vif.b <= req.b;
        vif.valid <= 1;
        @(negedge vif.clk);
        vif.valid <= 0;
        seq_item_port.item_done();
      end
    endtask
  endclass

  class add_monitor extends uvm_monitor;
    `uvm_component_utils(add_monitor)
    virtual add_if vif;
    uvm_analysis_port #(add_item) ap;
    function new(string name, uvm_component parent);
      super.new(name, parent);
      ap = new("ap", this);
    endfunction
    function void build_phase(uvm_phase phase);
      void'(uvm_config_db#(virtual add_if)::get(this, "", "vif", vif));
    endfunction
    task run_phase(uvm_phase phase);
      forever begin
        @(posedge vif.clk);
        if (vif.valid) begin
          add_item it = add_item::type_id::create("mon_it");
          it.a = vif.a;
          it.b = vif.b;
          @(negedge vif.clk);
          it.sum = vif.sum;
          ap.write(it);
        end
      end
    endtask
  endclass

  class add_scoreboard extends uvm_scoreboard;
    `uvm_component_utils(add_scoreboard)
    uvm_analysis_imp #(add_item, add_scoreboard) imp;
    int n_ok, n_bad;
    function new(string name, uvm_component parent);
      super.new(name, parent);
      imp = new("imp", this);
    endfunction
    function void write(add_item it);
      if (it.sum == it.a + it.b) begin
        n_ok++;
        `uvm_info("SB", {"ok: ", it.convert2string()}, UVM_MEDIUM)
      end else begin
        n_bad++;
        `uvm_error("SB", {"mismatch: ", it.convert2string()})
      end
    endfunction
    function void report_phase(uvm_phase phase);
      `uvm_info("SB", $sformatf("%0d transactions checked, %0d errors", n_ok + n_bad, n_bad), UVM_LOW)
    endfunction
  endclass

  class add_agent extends uvm_agent;
    `uvm_component_utils(add_agent)
    uvm_sequencer #(add_item) sqr;
    add_driver drv;
    add_monitor mon;
    function new(string name, uvm_component parent); super.new(name, parent); endfunction
    function void build_phase(uvm_phase phase);
      sqr = uvm_sequencer#(add_item)::type_id::create("sqr", this);
      drv = add_driver::type_id::create("drv", this);
      mon = add_monitor::type_id::create("mon", this);
    endfunction
    function void connect_phase(uvm_phase phase);
      drv.seq_item_port.connect(sqr.seq_item_export);
    endfunction
  endclass

  class add_env extends uvm_env;
    `uvm_component_utils(add_env)
    add_agent agt;
    add_scoreboard sb;
    function new(string name, uvm_component parent); super.new(name, parent); endfunction
    function void build_phase(uvm_phase phase);
      agt = add_agent::type_id::create("agt", this);
      sb = add_scoreboard::type_id::create("sb", this);
    endfunction
    function void connect_phase(uvm_phase phase);
      agt.mon.ap.connect(sb.imp);
    endfunction
  endclass

  class add_test extends uvm_test;
    `uvm_component_utils(add_test)
    add_env env;
    function new(string name, uvm_component parent); super.new(name, parent); endfunction
    function void build_phase(uvm_phase phase);
      env = add_env::type_id::create("env", this);
    endfunction
    function void end_of_elaboration_phase(uvm_phase phase);
      uvm_top.print_topology();
    endfunction
    task run_phase(uvm_phase phase);
      add_seq seq;
      phase.raise_objection(this);
      seq = add_seq::type_id::create("seq");
      seq.start(env.agt.sqr);
      #20;
      phase.drop_objection(this);
    endtask
  endclass

  // the same test with corner_seq in place of add_seq
  class corner_test extends add_test;
    `uvm_component_utils(corner_test)
    function new(string name, uvm_component parent); super.new(name, parent); endfunction
    function void build_phase(uvm_phase phase);
      add_seq::type_id::set_type_override(corner_seq::get_type());
      super.build_phase(phase);
    endfunction
  endclass
endpackage

module top;
  import uvm_pkg::*;
  import add_pkg::*;
  bit clk;
  always #5 clk = ~clk;
  add_if vif(clk);
  adder dut(vif);
  initial begin
    uvm_config_db#(virtual add_if)::set(null, "uvm_test_top.env.agt.*", "vif", vif);
    run_test();
  end
endmodule
